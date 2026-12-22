"""API test for the permissions tool against a fresh instance with sample data (PAKT_DEMO=1).

Logs in as various accounts (including setting up two-factor login) and checks
rights per area, roles, requests with approvals, segregation of duties, lifecycle, recertification,
reports and row-level security. Also additional levels, sessions, log search, access request, audit report,
fulfilment tasks, ticket system (Jira substitute), the agent in simulation mode, the reconciliation,
login with Microsoft (OpenID Connect test server), passkeys (software authenticator),
schedules and retention periods. It reads the credentials from the container's data folder and
does not print them.

    python tools/api-test.py [--base http://127.0.0.1:8091] [--container bt-test]

Run only against a test instance: the test changes data and sets up 2FA for the accounts.
"""

import argparse
import base64
import hashlib
import hmac
import http.cookiejar
import json
import struct
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time
import concurrent.futures
import datetime
import urllib.error
import urllib.request

PASSED = 0
FAILED = []
# The agent is a PowerShell script for Windows servers (AD, Exchange, Windows environment variables and rights).
# The test therefore only runs it on Windows; on Linux and macOS its runs are skipped,
# all checks of the agent interface still run.
POWERSHELL = shutil.which("powershell") or shutil.which("pwsh")
AGENT_RUNS = os.name == "nt" and POWERSHELL is not None


def powershell(args):
    return [POWERSHELL, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", *args]


def check(label, condition, detail=""):
    global PASSED
    if condition:
        PASSED += 1
        print(f"  ok   {label}")
    else:
        FAILED.append(label)
        print(f"  FAIL {label} {detail}")


def totp(secret_b32, offset=0):
    raw = secret_b32.replace(" ", "").upper()
    raw += "=" * (-len(raw) % 8)
    key = base64.b32decode(raw)
    step = int(time.time()) // 30 + offset
    digest = hmac.new(key, struct.pack(">Q", step), hashlib.sha1).digest()
    pos = digest[-1] & 0x0F
    code = (struct.unpack(">I", digest[pos:pos + 4])[0] & 0x7FFFFFFF) % 1_000_000
    return f"{code:06d}"


class Client:
    def __init__(self, base, name):
        self.base = base
        self.name = name
        self.csrf = ""
        self.jar = http.cookiejar.CookieJar()
        self.opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))

    def call(self, method, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(self.base + path, data=data, method=method)
        if data is not None:
            request.add_header("Content-Type", "application/json")
        if self.csrf:
            request.add_header("X-CSRF-Token", self.csrf)
        for key, value in getattr(self, "headers", {}).items():
            request.add_header(key, value)
        try:
            with self.opener.open(request) as response:
                raw = response.read()
                return response.status, raw, {k.lower(): v for k, v in response.headers.items()}
        except urllib.error.HTTPError as err:
            return err.code, err.read(), {k.lower(): v for k, v in err.headers.items()}

    def json(self, method, path, body=None):
        status, raw, _ = self.call(method, path, body)
        try:
            value = json.loads(raw.decode("utf-8-sig")) if raw else None
        except ValueError:
            value = raw
        return status, value

    def get(self, path):
        return self.json("GET", path)

    def post(self, path, body=None):
        return self.json("POST", path, {} if body is None else body)

    def patch(self, path, body):
        return self.json("PATCH", path, body)

    def delete(self, path):
        return self.json("DELETE", path)

    def login(self, username, password):
        status, value = self.post("/api/login", {"username": username, "password": password})
        if status != 200:
            raise SystemExit(f"Login of {username} failed: {status} {value}")
        self.csrf = value["csrf"]
        if value["next"] == "mfa_setup":
            status, setup = self.post("/api/mfa/setup/start")
            assert status == 200, (status, setup)
            status, codes = self.post("/api/mfa/setup/finish", {"code": totp(setup["secret"])})
            assert status == 200, (status, codes)
            TOTP_SECRETS[username] = setup["secret"]
        elif value["next"] == "mfa_verify" and username in TOTP_SECRETS:
            # A code is valid only once: if necessary wait for the next time step.
            for _ in range(3):
                status, _ = self.post("/api/login/mfa", {"code": totp(TOTP_SECRETS[username])})
                if status == 200:
                    break
                time.sleep(31 - time.time() % 30)
        status, info = self.get("/api/session")
        assert info["state"] == "full", info
        self.csrf = info["csrf"]
        return self


def container_engine():
    """Docker or Podman: the same choice as in the shell scripts (tools/lib.sh)."""
    lib = pathlib.Path(__file__).resolve().parent / "lib.sh"
    chosen = os.environ.get("PAKT_ENGINE", "")
    if not chosen:
        run = subprocess.run(["bash", "-c", '. "$1" && echo "$ENGINE"', "_", str(lib)], capture_output=True, text=True)
        chosen = run.stdout.strip()
    return chosen or "docker"


ENGINE = container_engine()

# TOTP secrets of the accounts set up in the test, for later logins.
TOTP_SECRETS = {}


def admin_account_id(admin, username):
    return next(a["id"] for a in admin.get("/api/admin")[1]["accounts"] if a["username"] == username)


def credentials(container):
    text = subprocess.run([ENGINE, "exec", container, "cat", "/data/initial-credentials.txt"], capture_output=True, text=True, check=True).stdout
    result = {}
    for line in text.splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[0].islower() and not line.startswith(("Credentials", "Accounts ")):
            result[parts[0]] = parts[1]
    return result


def test_versions():
    """Installed version from Cargo.toml and the versions the feed substitute (mock-siem.py) derives from it."""
    text = (pathlib.Path(__file__).resolve().parent.parent / "Cargo.toml").read_text(encoding="utf-8")
    installed = re.search(r'^version = "([^"]+)"', text, re.M).group(1)
    major, minor, patch = (int(x) for x in installed.split("-")[0].split(".")[:3])
    return {"installed": installed, "fix": f"{major}.{minor}.{patch + 1}", "next": f"{major}.{minor + 1}.0",
            "preview": f"{major}.{minor + 2}.0-rc.1"}


def by_name(items, name, key="name"):
    return next((item for item in items if item[key] == name), None)


V = test_versions()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", default="http://127.0.0.1:8091")
    parser.add_argument("--container", default="bt-test")
    args = parser.parse_args()
    creds = credentials(args.container)
    login = lambda user: Client(args.base, user).login(user, creds[user])  # noqa: E731

    print("Login")
    admin = login("admin")
    kraemer = login("t.kraemer")
    lang = login("p.lang")
    graf = login("c.graf")
    kaya = login("e.kaya")
    hr = login("personal")
    auditor = login("pruefer")
    anon = Client(args.base, "anon")
    check("no access without login", anon.get("/api/persons")[0] == 401)

    print("Session idle time")
    psql("UPDATE sessions SET last_seen_at = now() - interval '10 minutes' WHERE account_id = (SELECT id FROM accounts WHERE username = 'pruefer')")
    auditor.headers = {"X-Pakt-Background": "1"}
    auditor.get("/api/notifications")
    _, quiet = auditor.get("/api/session")
    del auditor.headers
    check("background poll does not extend the session", 1150 <= quiet.get("idle_left", 0) <= 1200, str(quiet.get("idle_left")))
    _, active = auditor.get("/api/session")
    check("an ordinary request extends it", active.get("idle_left", 0) >= 1790, str(active.get("idle_left")))

    _, persons = admin.get("/api/persons")
    pid = {p["name"]: p["id"] for p in persons}
    _, catalog = admin.get("/api/catalog")
    cid = {c["title"]: c["id"] for c in catalog}
    _, page = admin.get("/api/roles")
    rid = {r["name"]: r["id"] for r in page["roles"]}

    print("Visibility and row-level security")
    _, kaya_persons = kaya.get("/api/persons")
    areas = {p["area_name"] for p in kaya_persons}
    check("key user sees only the Vertriebs-GmbH", areas <= {"Vertrieb", "Marketing"} and len(kaya_persons) == 7, str(areas))
    check("foreign person returns 404", kaya.get(f"/api/persons/{pid['Tim Roth']}")[0] == 404)
    check("auditor sees all people", len(auditor.get("/api/persons")[1]) == 16)
    _, kaya_roles = kaya.get("/api/roles")
    names = {r["name"] for r in kaya_roles["roles"]}
    check("roles above visible (base role), foreign ones not", "Basisrolle" in names and "Rolle Buchhaltung" not in names, str(names))
    base_role = by_name(kaya_roles["roles"], "Basisrolle")
    check("members only from visible areas", base_role["member_count"] == 6, str(base_role["member_count"]))
    check("key user gets no account list", kaya_roles["accounts"] == [])

    print("Roles and why-chain")
    _, anna = admin.get(f"/api/persons/{pid['Anna Becker']}")
    role_names = {r["name"] for r in anna["roles"]}
    check("Anna has base role, role Vertrieb, Innendienst", {"Basisrolle", "Rolle Vertrieb", "Innendienst"} <= role_names, str(role_names))
    team = next(g for g in anna["grants"] if g["name"] == "Team Vertrieb")
    check("chain from role starts with the rule", team["chain"][0][0] == "Regel" and "Abteilung Vertrieb" in team["chain"][0][1], str(team["chain"]))
    marketing = next(g for g in anna["grants"] if g["name"] == "Marketing")
    check("temporary exception with a date", marketing["exception"] and marketing["valid_until"], str(marketing))
    status, value = kraemer.post(f"/api/persons/{pid['Anna Becker']}/grants/{team['id']}/revoke", {"reason": "Test"})
    check("right from a role cannot be revoked individually", status == 409, str(value))

    print("Requests and four-eyes principle")
    status, req = kaya.post("/api/requests", {"person_id": pid["Anna Becker"], "role_id": rid["Messeteam"], "change": "grant", "reason": "Messe 2027"})
    check("key user requests role", status == 201 and req["what"] == "Rolle Messeteam", str(req))
    check("key user may not grant directly",
          kaya.post(f"/api/persons/{pid['Anna Becker']}/grants", {"catalog_id": cid["CRM, Benutzer"], "reason": "Test"})[0] == 403)
    check("duplicate open request rejected",
          kaya.post("/api/requests", {"person_id": pid["Anna Becker"], "role_id": rid["Messeteam"], "change": "grant", "reason": "noch mal"})[0] == 409)
    check("own request cannot be approved", kaya.post(f"/api/requests/{req['id']}/decision", {"approve": True})[0] in (403,))
    status, done = kraemer.post(f"/api/requests/{req['id']}/decision", {"approve": True})
    check("manager approves role request", status == 200 and done["status"] == "approved", str(done))
    _, anna = admin.get(f"/api/persons/{pid['Anna Becker']}")
    check("Anna now has Team Messe via the role", any(g["name"] == "Team Messe" and g["role_id"] for g in anna["grants"]))

    status, value = kaya.post("/api/requests", {"person_id": pid["Elif Kaya"], "catalog_id": cid["Ordner Finanzen, ändern"], "change": "grant", "reason": "Projekt"})
    check("maximum duration requires an expiry", status == 422, str(value))
    status, value = kaya.post("/api/requests", {"person_id": pid["Elif Kaya"], "catalog_id": cid["Ordner Finanzen, ändern"], "change": "grant", "reason": "Projekt", "valid_until": "2099-01-01"})
    check("expiry beyond maximum duration rejected", status == 422, str(value))
    until = time.strftime("%Y-%m-%d", time.localtime(time.time() + 30 * 86400))
    status, high = kaya.post("/api/requests", {"person_id": pid["Elif Kaya"], "catalog_id": cid["Ordner Finanzen, ändern"], "change": "grant", "reason": "Projekt", "valid_until": until})
    check("high risk: chain with a second person", status == 201 and [x["step"] for x in high["steps"]][-1] == "second", str(high))
    status, step1 = kraemer.post(f"/api/requests/{high['id']}/decision", {"approve": True})
    check("first approval leaves the request open", status == 200 and step1["status"] == "open" and step1["approvals"] == ["Thomas Krämer"], str(step1))
    check("second approval by the same person rejected", kraemer.post(f"/api/requests/{high['id']}/decision", {"approve": True})[0] == 409)
    status, step2 = lang.post(f"/api/requests/{high['id']}/decision", {"approve": True})
    check("second person fulfils", status == 200 and step2["status"] == "approved", str(step2))
    _, elif_ = admin.get(f"/api/persons/{pid['Elif Kaya']}")
    fin = next((g for g in elif_["grants"] if g["name"] == "Finanzen"), None)
    check("right granted with expiry", fin is not None and fin["valid_until"], str(fin))
    status, value = kraemer.post(f"/api/persons/{pid['Elif Kaya']}/grants", {"catalog_id": cid["ERP · Bestellungen freigeben"], "reason": "Test"})
    check("high risk cannot be granted directly", status == 409 and value["code"] == "needs_request", str(value))

    print("Segregation of duties")
    _, reqs = graf.get("/api/requests")
    sod = next(r for r in reqs if r["what"] == "ERP · Zahlungen freigeben")
    check("request shows conflict", "Buchungen erfassen" in sod["conflict"], sod["conflict"])
    status, one = graf.get(f"/api/requests/{sod['id']}")
    check("single request by id", status == 200 and one["id"] == sod["id"] and one["what"] == sod["what"], str(one)[:200])
    status, impact = graf.get(f"/api/requests/{sod['id']}/impact")
    items = impact.get("items", []) if status == 200 else []
    check("impact: conflicting right is kept, with reason",
          any(i["title"] == "ERP · Buchungen erfassen" and i["state"] == "kept" and i["conflict"] for i in items), str(impact))
    check("impact: requested right is added",
          any(i["title"] == "ERP · Zahlungen freigeben" and i["state"] == "added" for i in items), str(impact))
    check("impact: unrelated rights stay hidden", all(i["title"].startswith("ERP") or i["conflict"] for i in items), str(items))
    check("unknown request: 404", graf.get("/api/requests/999999")[0] == 404 and graf.get("/api/requests/999999/impact")[0] == 404)
    check("manager approves (1 of 2)", graf.post(f"/api/requests/{sod['id']}/decision", {"approve": True})[1]["status"] == "open")
    status, value = admin.post(f"/api/requests/{sod['id']}/decision", {"approve": True})
    check("last approval without confirmation rejected", status == 409 and value["code"] == "sod_conflict", str(value))
    status, value = admin.post(f"/api/requests/{sod['id']}/decision", {"approve": True, "accept_conflict": True})
    check("fulfilled as an exception with confirmation", status == 200 and value["status"] == "approved", str(value))
    _, sara = admin.get(f"/api/persons/{pid['Sara Nowak']}")
    pay = next(g for g in sara["grants"] if g["name"] == "ERP · Zahlungen freigeben")
    check("exception marked and in the chain", pay["exception"] and any("Funktionstrennung" in c[0] for c in pay["chain"]))

    print("Withdrawal")
    status, crm = kaya.post("/api/requests", {"person_id": pid["Jonas Weber"], "catalog_id": cid["Team Messe"], "change": "grant", "reason": "Messe"})
    check("request submitted", status == 201)
    check("auditor may not withdraw", auditor.post(f"/api/requests/{crm['id']}/withdraw")[0] in (403, 404))
    status, value = kaya.post(f"/api/requests/{crm['id']}/withdraw")
    check("own request withdrawn", status == 200 and value["status"] == "withdrawn", str(value))

    print("Role suggestions")
    _, suggestions = kraemer.get("/api/roles/suggestions")
    crm = [x for x in suggestions if x["dept"] == "Vertrieb" and any(i["title"] == "CRM, Benutzer" for i in x["items"])]
    check("suggestion: CRM for the department Vertrieb", len(crm) == 1 and crm[0]["role"] is not None, str(suggestions))
    check("key user gets no suggestions", kaya.get("/api/roles/suggestions")[1] == [])

    print("Self-approval blocked (account linked to person)")
    status, own = kaya.post("/api/requests", {"person_id": pid["Thomas Krämer"], "catalog_id": cid["Postfach angebote@, senden als"], "change": "grant", "reason": "Vertretung Innendienst"})
    check("request for the person behind an account", status == 201, str(own))
    status, value = kraemer.post(f"/api/requests/{own['id']}/decision", {"approve": True})
    check("own person cannot be approved", status == 403, str(value))
    check("owner is affected themselves: replaced by manage", any("betroffen, ersatzweise" in step["label"] for step in own["steps"]), str(own["steps"]))
    status, value = lang.post(f"/api/requests/{own['id']}/decision", {"approve": True})
    check("another manager approves alone", status == 200 and value["status"] == "approved", str(value))
    check("granting directly to oneself is not allowed",
          kraemer.post(f"/api/persons/{pid['Thomas Krämer']}/grants", {"catalog_id": cid["Team Messe"], "reason": "Test"})[0] == 403)

    print("Owner approves")
    status, req = hr.post("/api/requests", {"person_id": pid["Lea Hoffmann"], "catalog_id": cid["Team Vertrieb"], "change": "grant", "reason": "Übergabe an den Vertrieb"})
    check("request with owner in the chain", status == 201 and [x["step"] for x in req["steps"]] == ["area", "owner"], str(req.get("steps")))
    status, value = lang.post(f"/api/requests/{req['id']}/decision", {"approve": True})
    check("manage fulfils, owner still missing", status == 200 and value["status"] == "open" and "Owner: Thomas Krämer" in value["waiting_for"], str(value))
    status, value = kraemer.post(f"/api/requests/{req['id']}/decision", {"approve": True})
    check("owner fulfils", status == 200 and value["status"] == "approved", str(value))

    print("Approval chain by rules")
    offers = next(c for c in admin.get("/api/catalog")[1] if c["title"] == "Postfach angebote@, senden als")
    body = {k: offers[k] for k in ["title", "section", "system", "name", "tech", "level", "risk", "description", "owner_id", "max_days", "active", "privileged", "max_hours"]}
    check("chain 'managers only' set", admin.patch(f"/api/admin/catalog/{offers['id']}", {**body, "chain": ["manager"]})[0] == 204)
    check("'second person' without area rejected", admin.patch(f"/api/admin/catalog/{offers['id']}", {**body, "chain": ["second"]})[0] == 422)
    status, req = hr.post("/api/requests", {"person_id": pid["Elif Kaya"], "catalog_id": offers["id"], "change": "grant", "reason": "Urlaubsvertretung"})
    check("request waits for the managers", status == 201 and "Vorgesetzte: Thomas Krämer" in req["waiting_for"], str(req.get("waiting_for")))
    status, value = lang.post(f"/api/requests/{req['id']}/decision", {"approve": True})
    check("another manager is not responsible", status == 403, str(value))
    status, value = kraemer.post(f"/api/requests/{req['id']}/decision", {"approve": True})
    check("manager approves", status == 200 and value["status"] == "approved", str(value))

    print("Delegation")
    today = datetime.date.today()
    check("delegation created", kraemer.post("/api/me/delegations", {"delegate_id": admin_account_id(admin, "e.kaya"), "starts": str(today), "ends": str(today + datetime.timedelta(days=7)), "reason": "Urlaub"})[0] == 201)
    check("delegation longer than three months rejected", kraemer.post("/api/me/delegations", {"delegate_id": admin_account_id(admin, "e.kaya"), "starts": str(today), "ends": str(today + datetime.timedelta(days=120))})[0] == 422)
    _, page = kaya.get("/api/me/delegations")
    check("key user sees whom she represents", any(d["account_name"] == "Thomas Krämer" for d in page["to_me"]), str(page))
    status, req = hr.post("/api/requests", {"person_id": pid["Lea Hoffmann"], "catalog_id": cid["Ordner Vertrieb, ändern"], "change": "grant", "reason": "Übergabe"})
    check("request submitted", status == 201, str(req))
    _, listed = kaya.get("/api/requests")
    check("delegate may decide", next(r for r in listed if r["id"] == req["id"])["can_decide"])
    check("steps name what the own approval completes", all(any(s["mine"] for s in r["steps"]) == r["can_decide"] for r in listed), str(listed)[:300])
    status, value = kaya.post(f"/api/requests/{req['id']}/decision", {"approve": True})
    check("approved as delegate", status == 200 and value["status"] == "approved" and "Vertretung für Thomas Krämer" in value["decided_by"], str(value))

    print("Rejecting with a reason, queries")
    status, req = kaya.post("/api/requests", {"person_id": pid["Lea Hoffmann"], "catalog_id": cid["CRM, Benutzer"], "change": "grant", "reason": "Projekt"})
    check("request submitted", status == 201, str(req))
    status, value = kaya.post(f"/api/requests/{req['id']}/comments", {"text": "Ab Montag, bitte bis Freitag entscheiden."})
    check("query written", status == 201, str(value))
    _, comments = kraemer.get(f"/api/requests/{req['id']}/comments")
    check("manager reads the query", len(comments) == 1 and comments[0]["name"] == "Elif Kaya", str(comments))
    check("rejecting without a reason rejected", kraemer.post(f"/api/requests/{req['id']}/decision", {"approve": False})[0] == 422)
    status, value = kraemer.post(f"/api/requests/{req['id']}/decision", {"approve": False, "reason": "Lea tritt aus, kein neues Recht mehr"})
    check("rejected with a reason", status == 200 and value["status"] == "rejected" and "tritt aus" in value["decision_reason"], str(value))
    _, notes = kaya.get("/api/notifications")
    check("requester learns the reason", any("Abgelehnt" in n["subject"] and "tritt aus" in n["body"] for n in notes["items"]), str(notes["items"][:3]))

    print("Bulk request")
    until180 = str(today + datetime.timedelta(days=90))
    status, batch = kaya.post("/api/requests/batch", {"person_id": pid["Jonas Weber"], "items": [{"catalog_id": cid["Ordner Marketing, lesen"]}, {"catalog_id": cid["Team Marketing"]}], "reason": "Projekt Katalog", "valid_until": until180})
    check("two requests in one", status == 201 and len(batch) == 2 and batch[0]["batch_id"] == batch[1]["batch_id"], str(batch))
    status, value = kaya.post("/api/requests/batch", {"person_id": pid["Markus Schulz"], "items": [{"catalog_id": cid["ERP · Bestellungen anlegen"]}], "reason": "x"})
    check("bulk request only in own area", status in (403, 404), str(value))

    print("Privileged rights for hours")
    webshop = cid["Webshop, Administrator"]
    check("without hours rejected", kaya.post("/api/requests", {"person_id": pid["Elif Kaya"], "catalog_id": webshop, "change": "grant", "reason": "Wartung"})[0] == 422)
    check("too many hours rejected", kaya.post("/api/requests", {"person_id": pid["Elif Kaya"], "catalog_id": webshop, "change": "grant", "reason": "Wartung", "hours": 30})[0] == 422)
    status, value = kraemer.post(f"/api/persons/{pid['Elif Kaya']}/grants", {"catalog_id": webshop, "reason": "Wartung"})
    check("direct does not work", status == 409 and value["code"] == "needs_request", str(value))
    status, jit = kaya.post("/api/requests", {"person_id": pid["Elif Kaya"], "catalog_id": webshop, "change": "grant", "reason": "Wartung Shop", "hours": 4})
    check("request for 4 hours", status == 201 and jit["hours"] == 4, str(jit))
    kraemer.post(f"/api/requests/{jit['id']}/decision", {"approve": True})
    status, value = lang.post(f"/api/requests/{jit['id']}/decision", {"approve": True})
    check("owner and second person approve", status == 200 and value["status"] == "approved", str(value))
    _, elif_now = admin.get(f"/api/persons/{pid['Elif Kaya']}")
    shop = next((g for g in elif_now["grants"] if g["name"] == "Webshop-Admin"), None)
    check("right expires after hours", shop is not None and shop["valid_until"].endswith("Uhr"), str(shop))

    print("Comparison")
    status, cmp = kraemer.get(f"/api/persons/{pid['Elif Kaya']}/compare/{pid['Anna Becker']}")
    check("comparison shows what is missing", status == 200 and any(r["a_source"] == "" and r["b_source"] for r in cmp["rows"]), str(cmp)[:200])
    check("comparison with invisible person: 404", kaya.get(f"/api/persons/{pid['Elif Kaya']}/compare/{pid['Tim Roth']}")[0] == 404)

    print("Lifecycle")
    person = {"name": "Nina Test", "email": "n.test@example.com", "dept": "Vertrieb", "function": "Innendienst",
              "manager": "Thomas Krämer", "area_id": anna["person"]["area_id"], "entry_date": until}
    status, nina = kaya.post("/api/persons", person)
    check("key user creates person", status == 201 and nina["status"] == "joining", str(nina))
    check("roles assigned immediately by rule", nina["grants"] >= 6, str(nina.get("grants")))
    accounting_area = admin.get(f"/api/persons/{pid['Tim Roth']}")[1]["person"]["area_id"]
    check("key user may not create in a foreign area", kaya.post("/api/persons", {**person, "name": "X Y", "area_id": accounting_area})[0] == 403)
    check("invalid email rejected", kaya.post("/api/persons", {**person, "email": "kaputt"})[0] == 422)
    marketing_area = admin.get(f"/api/persons/{pid['Petra Lang']}")[1]["person"]["area_id"]
    status, moved = kraemer.patch(f"/api/persons/{pid['Anna Becker']}", {**person, "name": "Anna Becker", "email": "a.becker@example.com",
                                  "dept": "Marketing", "function": "Content", "area_id": marketing_area, "entry_date": "2022-04-01"})
    check("transfer reassigns roles", status == 200 and any("Rolle Marketing" in a for a in moved["added"])
          and any("Rolle Vertrieb" in r for r in moved["removed"]), str(moved))
    _, anna = admin.get(f"/api/persons/{pid['Anna Becker']}")
    check("direct exception stays on transfer", any(g["name"] == "Marketing" and g["role_id"] is None for g in anna["grants"]))
    check("Messeteam (by hand) stays in the same company", any(r["name"] == "Messeteam" for r in anna["roles"]))
    tomorrow = time.strftime("%Y-%m-%d", time.localtime(time.time() + 86400))
    check("HR schedules exit", hr.post(f"/api/persons/{pid['Jonas Weber']}/exit", {"date": tomorrow, "reason": "Kündigung"})[0] == 204)
    check("HR may not remove immediately", hr.post(f"/api/persons/{pid['Elif Kaya']}/exit", {"date": "", "reason": "Test"})[0] == 403)
    check("exit cancelled again", hr.post(f"/api/persons/{pid['Jonas Weber']}/exit/cancel")[0] == 204)
    check("manager removes immediately", kraemer.post(f"/api/persons/{pid['Lea Hoffmann']}/exit", {"date": "", "reason": "letzter Arbeitstag"})[0] == 204)
    _, lea = admin.get(f"/api/persons/{pid['Lea Hoffmann']}")
    check("exited without rights and roles", lea["person"]["status"] == "left" and not lea["grants"] and not lea["roles"], str(lea["person"]["status"]))
    check("no rights for exited people",
          kraemer.post("/api/requests", {"person_id": pid["Lea Hoffmann"], "catalog_id": cid["CRM, Benutzer"], "change": "grant", "reason": "Test"})[0] == 409)

    print("External staff, technical accounts, dormancy")
    ext = {**person, "name": "Eva Extern", "email": "e.extern@agentur.example", "kind": "external", "personnel_no": "E-7001"}
    check("external staff without sponsor rejected", kaya.post("/api/persons", ext)[0] == 422)
    check("external staff without end date rejected", kaya.post("/api/persons", {**ext, "sponsor_id": pid["Elif Kaya"]})[0] == 422)
    status, eva = kaya.post("/api/persons", {**ext, "sponsor_id": pid["Elif Kaya"], "exit_date": str(today + datetime.timedelta(days=60))})
    check("external staff with sponsor and end date", status == 201 and eva["kind"] == "external" and eva["sponsor_name"] == "Elif Kaya", str(eva))
    check("external staff get no rule roles for employees", eva["grants"] == 0, str(eva.get("grants")))
    check("end date beyond one year rejected", kaya.post(f"/api/persons/{eva['id']}/exit", {"date": str(today + datetime.timedelta(days=500)), "reason": "Verlängerung"})[0] == 422)
    check("duplicate personnel number rejected", kaya.post("/api/persons", {**ext, "name": "Eva Zwei", "sponsor_id": pid["Elif Kaya"], "exit_date": str(today + datetime.timedelta(days=30))})[0] == 409)
    tech = {**person, "name": "svc-druck", "email": "", "kind": "technical", "function": "Druckaufträge", "sponsor_id": pid["Thomas Krämer"], "personnel_no": ""}
    status, svc = kraemer.post("/api/persons", tech)
    check("technical account without email, with responsible person", status == 201 and svc["kind"] == "technical", str(svc))
    status, value = kraemer.post(f"/api/persons/{pid['Elif Kaya']}/suspend", {"from": str(today), "until": str(today + datetime.timedelta(days=30)), "reason": "Elternzeit"})
    check("rights dormant", status == 204, str(value))
    _, elif_s = kraemer.get(f"/api/persons/{pid['Elif Kaya']}")
    check("status 'dormant', rights stay stored", elif_s["person"]["status"] == "suspended" and len(elif_s["grants"]) > 0, elif_s["person"]["status"])
    check("no new requests while dormant",
          hr.post("/api/requests", {"person_id": pid["Elif Kaya"], "catalog_id": cid["Team Marketing"], "change": "grant", "reason": "x y"})[0] == 409)
    check("dormancy ended", kraemer.post(f"/api/persons/{pid['Elif Kaya']}/resume")[0] == 204)

    print("Rules with several attributes")
    holding_area = next(a["id"] for a in admin.get("/api/me")[1]["areas"] if a["parent"] is None)
    status, leipzig = admin.post("/api/roles", {"area_id": holding_area, "name": "Standort Leipzig", "description": "", "owner_id": None, "auto": True, "rule": {"locations": ["Leipzig"], "kinds": ["employee"]}})
    check("role by location created", status == 201, str(leipzig))
    status, sync = admin.post(f"/api/roles/{leipzig['id']}/items", {"catalog_id": cid["Team Messe"]})
    check("location rule matches exactly Leipzig", status == 200 and any("Markus Schulz" in a for a in sync["added"]) and not any("Anna" in a for a in sync["added"]), str(sync))
    check("rule without person type rejected", admin.patch(f"/api/roles/{leipzig['id']}", {"area_id": holding_area, "name": "Standort Leipzig", "description": "", "owner_id": None, "auto": True, "rule": {"locations": ["Leipzig"], "kinds": []}})[0] == 422)
    admin.delete(f"/api/roles/{leipzig['id']}")

    print("Import from the HR department")
    jonas_entry = (today + datetime.timedelta(days=4)).strftime("%d.%m.%Y")
    # Within the 14 days in which joining still creates checklist items: those are overdue then.
    joined = (today - datetime.timedelta(days=10)).strftime("%d.%m.%Y")
    csv = "\n".join([
        "Personalnummer;Name;E-Mail;Bereich;Abteilung;Funktion;Führungskraft;Eintritt;Austritt;Standort;Kostenstelle;Vertragsart;Art;Sponsor",
        f"P-9001;Ida Import;i.import@example.com;Vertrieb;Vertrieb;Innendienst;Thomas Krämer;{joined};;Hamburg;4100;Festanstellung;;",
        f"E-9002;Kai Extern;k.extern@agentur.example;Marketing;Marketing;Grafik;Petra Lang;15.11.2026;{(today + datetime.timedelta(days=90)).strftime('%d.%m.%Y')};Hamburg;;Dienstleistung;Extern;Petra Lang",
        f"P-1002;Jonas Weber;j.weber@example.com;Vertrieb;Vertrieb;Innendienst;Thomas Krämer;{jonas_entry};;Bremen;4100;Festanstellung;;",
        "P-9003;;x@example.com;Gibtsnicht;IT;Test;;01.12.2026;;;;;;",
    ])
    status, preview = kaya.post("/api/persons/import", {"csv": csv, "apply": False})
    actions = {r["personnel_no"]: r["action"] for r in preview.get("rows", []) if r["line"]}
    check("preview: new, changed, errors", status == 200 and not preview["applied"] and actions.get("P-9001") == "neu" and actions.get("E-9002") == "neu"
          and actions.get("P-1002") == "geändert" and actions.get("P-9003") == "Fehler", str(actions))
    jonas_row = next(r for r in preview["rows"] if r["personnel_no"] == "P-1002")
    check("change is named", "Standort: Hamburg → Bremen" in jonas_row["detail"], jonas_row["detail"])
    check("preview changes nothing", not any(p["name"] == "Ida Import" for p in kaya.get("/api/persons")[1]))
    status, result = kaya.post("/api/persons/import", {"csv": csv, "apply": True})
    check("adopted", status == 200 and result["applied"] and result["created"] == 2 and result["updated"] == 1, str({k: result.get(k) for k in ("created", "updated", "errors")}))
    people = {p["name"]: p for p in kaya.get("/api/persons")[1]}
    check("new person with roles and manager", people.get("Ida Import", {}).get("grants", 0) >= 6 and people["Ida Import"]["manager"] == "Thomas Krämer", str(people.get("Ida Import")))
    check("external with sponsor", people.get("Kai Extern", {}).get("sponsor_name") == "Petra Lang", str(people.get("Kai Extern")))
    check("Bremen adopted", people["Jonas Weber"]["location"] == "Bremen")
    check("import in a foreign area rejected", kaya.post("/api/persons/import", {"csv": csv.replace("Vertrieb;Vertrieb", "Buchhaltung;Vertrieb"), "apply": False})[1]["errors"] >= 1)
    # Import follows the same rules as entering a person by hand.
    far = (today + datetime.timedelta(days=400)).strftime("%d.%m.%Y")
    soon = (today + datetime.timedelta(days=90)).strftime("%d.%m.%Y")
    rules_csv = "\n".join([
        "Personalnummer;Name;E-Mail;Bereich;Abteilung;Funktion;Führungskraft;Eintritt;Austritt;Art;Sponsor",
        "P-9101;Sam Selbst;s.selbst@example.com;Vertrieb;Vertrieb;Innendienst;Elif Kaya;01.12.2026;;;",
        f"E-9102;Eva Fern;e.fern@agentur.example;Marketing;Marketing;Grafik;;01.12.2026;{far};Extern;Petra Lang",
        f"E-9103;Ole Unter;o.unter@agentur.example;Marketing;Marketing;Grafik;;01.12.2026;{soon};Extern;Kai Extern",
        f"E-9104;Uwe Niemand;u.niemand@agentur.example;Marketing;Marketing;Grafik;;01.12.2026;{soon};Extern;Gibt Es Nicht",
    ])
    status, rules = kaya.post("/api/persons/import", {"csv": rules_csv, "apply": False})
    details = {r["personnel_no"]: (r["action"], r["detail"]) for r in rules.get("rows", []) if r["line"]}
    check("import: 'requests' level does not enter itself as manager", details.get("P-9101", ("",))[0] == "Fehler" and "Führungskraft" in details["P-9101"][1], str(details.get("P-9101")))
    check("import: end date for external staff at most one year", details.get("E-9102", ("",))[0] == "Fehler" and "Enddatum" in details["E-9102"][1], str(details.get("E-9102")))
    check("import: sponsor must be actively employed", details.get("E-9103", ("",))[0] == "Fehler" and "Sponsor" in details["E-9103"][1], str(details.get("E-9103")))
    check("import: unknown sponsor rejected", details.get("E-9104", ("",))[0] == "Fehler" and "Sponsor" in details["E-9104"][1], str(details.get("E-9104")))

    print("Link account to person")
    auditor_id = admin_account_id(admin, "pruefer")
    check("audit account linked to person", admin.post(f"/api/admin/accounts/{auditor_id}/profile", {"person_id": pid["Lars Brandt"], "email": ""})[0] == 204)
    accounts = admin.get("/api/admin")[1]["accounts"]
    linked = next(a for a in accounts if a["id"] == auditor_id)
    check("email taken over from the person", linked["person_name"] == "Lars Brandt" and linked["email"] == "l.brandt@example.com", str(linked))
    check("person with only one account", admin.post(f"/api/admin/accounts/{admin_account_id(admin, 'personal')}/profile", {"person_id": pid["Lars Brandt"], "email": ""})[0] == 409)

    print("Maintain roles")
    vertrieb_area = elif_["person"]["area_id"]
    role = {"area_id": vertrieb_area, "name": "Außendienst Test", "description": "", "owner_id": None, "auto": True, "rule": {"functions": ["Außendienst"]}}
    check("key user may not create a role", kaya.post("/api/roles", role)[0] == 403)
    status, new_role = kraemer.post("/api/roles", role)
    check("manager creates role", status == 201, str(new_role))
    status, sync = kraemer.post(f"/api/roles/{new_role['id']}/items", {"catalog_id": cid["CRM, Benutzer"]})
    check("right in role reaches Elif", status == 200 and any("Elif Kaya" in a for a in sync["added"]), str(sync))
    status, value = kraemer.post(f"/api/roles/{new_role['id']}/items", {"catalog_id": cid["ERP · Bestellungen freigeben"]})
    check("high-risk right in role with rule rejected", status == 409 and "Regel" in str(value), str(value))
    manual = dict(role, name="Außendienst ohne Regel", auto=False, rule={})
    status, manual_role = kraemer.post("/api/roles", manual)
    check("role without rule created", status == 201, str(manual_role))
    status, value = kraemer.post(f"/api/roles/{manual_role['id']}/items", {"catalog_id": cid["ERP · Bestellungen freigeben"]})
    check("role without conflict can be extended", status == 200, str(value))
    status, value = kraemer.post(f"/api/roles/{manual_role['id']}/items", {"catalog_id": cid["ERP · Bestellungen anlegen"]})
    check("conflict within a role rejected", status == 409, str(value))
    check("role without rule deleted", kraemer.delete(f"/api/roles/{manual_role['id']}")[0] == 200)
    check("role recertified", kraemer.post(f"/api/roles/{new_role['id']}/recertify")[0] == 204)
    status, sync = kraemer.delete(f"/api/roles/{new_role['id']}")
    check("role deleted, rights gone", status == 200 and sync["removed"], str(sync))
    check("role of another company cannot be changed", kraemer.delete(f"/api/roles/{rid['Rolle Buchhaltung']}")[0] == 404)

    print("Recertification")
    _, reviews = kraemer.get("/api/reviews")
    review = reviews[0]
    check("running recertification visible", review["total"] >= 1 and review["can_manage"], str(review))
    _, detail = kraemer.get(f"/api/reviews/{review['id']}")
    item = detail["items"][0]
    check("revocation without note rejected", kraemer.post(f"/api/reviews/{review['id']}/items/{item['id']}", {"keep": False, "note": ""})[0] == 422)
    check("auditor may not decide", auditor.post(f"/api/reviews/{review['id']}/items/{item['id']}", {"keep": True})[0] == 403)
    check("entry revoked", kraemer.post(f"/api/reviews/{review['id']}/items/{item['id']}", {"keep": False, "note": "nicht mehr nötig"})[0] == 204)
    check("deciding twice is not possible", kraemer.post(f"/api/reviews/{review['id']}/items/{item['id']}", {"keep": True})[0] == 409)
    status, value = kraemer.post("/api/reviews", {"area_id": vertrieb_area, "title": "Prüfung Vertrieb", "due_date": until})
    check("new recertification started", status == 201, str(value))
    check("recertification completed", kraemer.post(f"/api/reviews/{review['id']}/close")[0] == 204)

    print("Reports")
    _, report = admin.get("/api/reports")
    check("segregation of duties: Markus and Sara", {f["person_name"] for f in report["sod"]} >= {"Markus Schulz", "Sara Nowak"}, str(report["sod"]))
    check("role Marketing is overdue", any(r["name"] == "Rolle Marketing" for r in report["stale_roles"]))
    check("high risks listed", len(report["high_risk"]) >= 2)
    _, kaya_report = kaya.get("/api/reports")
    check("key user report without foreign areas", all(f["person_name"] != "Sara Nowak" for f in kaya_report["sod"]))
    status, raw, headers = admin.call("GET", "/api/reports/grants.csv")
    text = raw.decode("utf-8")
    check("CSV with BOM and header row", status == 200 and text.startswith("﻿\"Person\";") and "text/csv" in headers.get("content-type", ""))
    check("CSV as download", "attachment" in headers.get("content-disposition", ""))

    print("Maintain catalogue and segregation of duties")
    entry = {"title": "Test Recht", "section": "Anwendungen", "system": "ad", "name": "Test", "tech": "GG_Test", "level": "Benutzer",
             "risk": "low", "description": "", "owner_id": None, "max_days": 30, "active": True}
    check("only admins maintain the catalogue", kraemer.post("/api/admin/catalog", entry)[0] == 403)
    check("entry created", admin.post("/api/admin/catalog", entry)[0] == 201)
    check("duplicate title rejected", admin.post("/api/admin/catalog", entry)[0] == 409)
    _, catalog = admin.get("/api/catalog")
    cid = {c["title"]: c["id"] for c in catalog}
    status, value = admin.patch(f"/api/admin/catalog/{cid['Team Vertrieb']}", {**entry, "title": "Team Vertrieb", "active": False})
    check("decommissioning a role right rejected", status == 409, str(value))
    status, value = admin.post("/api/admin/conflicts", {"a_id": cid["Test Recht"], "b_id": cid["CRM, Benutzer"], "reason": "Test"})
    check("segregation-of-duties rule created", status == 201, str(value))
    _, conflicts = admin.get("/api/conflicts")
    test_conflict = next(c for c in conflicts if c["a_title"] == "Test Recht" or c["b_title"] == "Test Recht")
    check("rule removed", admin.delete(f"/api/admin/conflicts/{test_conflict['id']}")[0] == 204)

    print("Notifications")
    _, notes = kraemer.get("/api/notifications")
    check("manager has notifications", notes["unread"] > 0 and any("Antrag" in n["subject"] for n in notes["items"]), str(notes["unread"]))
    check("marked as read", kraemer.post("/api/notifications/read")[0] == 204 and kraemer.get("/api/notifications")[1]["unread"] == 0)
    mails = []
    for _ in range(12):
        try:
            with urllib.request.urlopen("http://127.0.0.1:8025/api/v1/messages?limit=200") as response:
                mails = json.loads(response.read()).get("messages", [])
        except Exception:
            mails = []
        if any(any(t.get("Address") == "t.kraemer@example.com" for t in m.get("To", [])) for m in mails):
            break
        time.sleep(3)
    check("emails sent to Thomas Krämer", any(any(t.get("Address") == "t.kraemer@example.com" for t in m.get("To", [])) for m in mails), f"{len(mails)} Mails")
    check("subject with Pakt prefix", any(m.get("Subject", "").startswith("Pakt: ") for m in mails))

    print("Reminder and escalation")
    open_req = next(r for r in admin.get("/api/requests")[1] if r["status"] == "open")
    subprocess.run([ENGINE, "exec", "bt-test-db", "psql", "-U", "postgres", "-d", "pakt", "-q", "-c",
                    f"UPDATE requests SET created_at = now() - interval '8 days' WHERE id = {open_req['id']}"], check=True, capture_output=True)
    subprocess.run([ENGINE, "restart", args.container], check=True, capture_output=True)
    for _ in range(30):
        time.sleep(1)
        try:
            if admin.get("/api/session")[0] == 200:
                break
        except Exception:
            pass
    _, admin_notes = admin.get("/api/notifications")
    check("escalation to the administrators", any(f"#{open_req['id']}" in n["subject"] and "Eskalation" in n["subject"] for n in admin_notes["items"]), str([n["subject"] for n in admin_notes["items"][:5]]))
    _, listed = admin.get("/api/requests")
    check("request marked as escalated", next(r for r in listed if r["id"] == open_req["id"])["escalated"])

    print("Overview and log")
    _, overview = kraemer.get("/api/overview")
    check("overview with weekdays", len(overview["week"]) == 5 and overview["week_label"].startswith("KW"), str(overview["week"]))
    check("dates computed", any(e["kind"] == "join" for e in overview["events"]), str([e["kind"] for e in overview["events"]]))
    _, drifts = kraemer.get("/api/drifts")
    check("reconciliation lists deviations", len(drifts) > 0)
    _, audit = admin.get("/api/admin/audit")
    check("log chain intact", audit["chain_ok"])
    actions = {e["action"] for e in audit["entries"]}
    check("log contains the new events",
          {"antrag_freigegeben", "austritt_sofort", "rolle_angelegt", "rezertifizierung_entzogen", "bericht_exportiert",
           "personen_importiert", "vertretung_angelegt", "ruhen_geplant", "sammelantrag_gestellt", "antrag_kommentiert"} <= actions,
          str(actions))

    round7a(args, admin, kraemer, lang, kaya, hr, auditor, pid, cid)
    integrations(args, creds, login, admin, kraemer, kaya, auditor, graf, pid, cid)
    situation(admin, graf, auditor, kaya)
    round4(args, admin, graf, kaya, auditor, lang, hr, pid)
    round6(args, creds, admin, pid)
    round7(args, admin, lang)
    round5(args, creds, admin, auditor, kaya, pid)
    hardening(args, admin)
    concurrent_limiter(args, admin)
    review_dec3(args, admin)
    usability(admin, login, pid, cid)
    my_team_access(login, pid)
    my_team_read(login, pid)
    my_team_rights(login, admin, pid, cid)
    my_team_entry(args, login, admin, cid)
    rights_kind(admin)
    my_team_exit(login, admin, pid)
    review_findings(args, login, admin, pid, cid)
    offboarding_file(args, login, admin, pid)
    standard_package(admin, login)
    round7b(args, creds, admin, pid, cid)

    print(f"\n{PASSED} passed, {len(FAILED)} failed")
    if FAILED:
        for label in FAILED:
            print(f"  - {label}")
        sys.exit(1)


def situation(admin, graf, auditor, kaya):
    """Dashboard: daily values, variables, visibility, timeline of the runs, log only with additional level."""
    print("Dashboard")
    areas = {a["name"]: a["id"] for a in admin.get("/api/admin")[1]["areas"]}
    status, d = admin.get("/api/dashboard")
    check("dashboard: 30 days up to today", status == 200 and d["days"] == 30 and d["is_today"] and len(d["labels"]) == 30
          and all(len(d[k]) == 30 for k in ("requested", "decided", "open_series", "task_series", "drift_series", "weekdays", "weekend")), str(status))
    check("dashboard: trend from the sample data", sum(d["requested"]) >= 10 and sum(d["decided"]) >= 10, f"{sum(d['requested'])}/{sum(d['decided'])}")
    check("dashboard: open requests on the last day as in the list", d["open_series"][-1] == len(d["requests"]), f"{d['open_series'][-1]} / {len(d['requests'])}")
    check("dashboard: deviations on the last day as in the key figure", d["drift_series"][-1] == d["drifts"], f"{d['drift_series'][-1]} / {d['drifts']}")
    check("dashboard: deviations per system add up to the total", sum(s["count"] for s in d["drift_systems"]) == d["drifts"])
    lanes = {lane["system"]: lane for lane in d["lanes"]}
    check("timeline: four directory systems and the ticket system", {"ad", "entra", "files", "exchange", "ticket"} <= set(lanes), str(set(lanes)))
    check("timeline: 48 half hours per system", all(sum(seg["size"] for seg in lane["segments"]) == 48 for lane in d["lanes"]))
    check("timeline: warning for the file server from the history", any(seg["state"] == "warn" for seg in lanes["files"]["segments"]))
    check("timeline: agent just reported", lanes["ad"]["state"] == "ok" and "srv-mgmt01" in lanes["ad"]["source"] and ("min" in lanes["ad"]["last"] or "gerade" in lanes["ad"]["last"]), str(lanes["ad"]))
    check("timeline: ticket system with runs", lanes["ticket"]["source"] == "Jira" and lanes["ticket"]["state"] in ("ok", "error"), str(lanes["ticket"]))
    check("timeline: axis with four times", len(d["lane_axis"]) == 4)
    check("events: administrator sees the log", d["log_audit"] and any(line["level"] == "audit" for line in d["log"]))
    _, g = graf.get("/api/dashboard")
    check("events: manage without log", not g["log_audit"] and all(line["level"] != "audit" for line in g["log"]))
    check("dashboard: accounting sees only own requests", g["requests"] and all(r["area_name"] == "Buchhaltung" for r in g["requests"]),
          str([r["area_name"] for r in g["requests"]]))
    check("dashboard: auditor reads the log", auditor.get("/api/dashboard")[1]["log_audit"])
    check("dashboard: accounts without a person count only for administrators", d["orphans"] >= 1 and kaya.get("/api/dashboard")[1]["orphans"] < d["orphans"],
          f"{d['orphans']}")
    status, week = admin.get("/api/dashboard?days=7")
    check("period 7 days", status == 200 and len(week["labels"]) == 7 and week["range_label"].count(".") >= 4)
    check("unknown period rejected", admin.get("/api/dashboard?days=12")[0] == 422)
    check("unknown system rejected", admin.get("/api/dashboard?system=mainframe")[0] == 422)
    check("unknown risk rejected", admin.get("/api/dashboard?risk=extrem")[0] == 422)
    check("foreign area as variable refused", graf.get(f"/api/dashboard?area={areas['Beispiel Vertrieb GmbH']}")[0] == 404)
    past = (datetime.date.today() - datetime.timedelta(days=10)).isoformat()
    status, old = admin.get(f"/api/dashboard?days=7&end={past}")
    check("period in the past", status == 200 and not old["is_today"] and old["end"] == past, str(old.get("end")))
    status, future = admin.get("/api/dashboard?days=7&end=2099-01-01")
    check("end in the future counts as today", status == 200 and future["is_today"])
    _, high = admin.get("/api/dashboard?risk=high")
    check("variable risk filters the requests", high["requests"] and all(r["risk"] == "high" for r in high["requests"]), str([r["risk"] for r in high["requests"]]))
    _, files = admin.get("/api/dashboard?system=files")
    check("variable system filters requests and deviations",
          all(r["system"] == "files" and r["role_id"] is None for r in files["requests"])
          and all(s["system"] == "files" for s in files["drift_systems"]), str(files["drift_systems"]))
    _, vertrieb = admin.get(f"/api/dashboard?area={areas['Beispiel Vertrieb GmbH']}")
    check("variable area filters the requests", vertrieb["requests"] and all(r["person_name"] != "Sara Nowak" for r in vertrieb["requests"])
          and len(vertrieb["requests"]) < len(d["requests"]), f"{len(vertrieb['requests'])} / {len(d['requests'])}")
    check("variable area: recertification of the Vertriebs-GmbH remains", vertrieb["review"] is not None)
    _, buha = admin.get(f"/api/dashboard?area={areas['Buchhaltung']}")
    check("variable area: no recertification in accounting", buha["review"] is None)
    check("dashboard without login refused", Client(admin.base, "anonym").get("/api/dashboard")[0] == 401)


def round4(args, admin, graf, kaya, auditor, lang, hr, pid):
    """My tasks, bulk actions, costs, equipment, checklists, import, API keys, operations, language."""
    today = datetime.date.today()
    areas = {a["name"]: a["id"] for a in admin.get("/api/admin")[1]["areas"]}
    accounts = {a["username"]: a["id"] for a in admin.get("/api/admin")[1]["accounts"]}

    print("My tasks")
    status, work = admin.get("/api/my/work")
    parts = ("decide", "tasks", "checklist", "expiring", "returns")
    check("My tasks: all sections", status == 200 and all(k in work for k in parts + ("reviews", "total")), str(status))
    check("My tasks: total matches", work["total"] == sum(len(work[k]) for k in parts) + sum(r["open_for_me"] for r in work["reviews"]))
    check("My tasks: overdue return of the warehouse key", any(r["asset_label"] == "Schlüssel Lager 1" and r["overdue"] for r in work["returns"]), str(work["returns"]))
    check("My tasks: checklist items for administrators", len(work["checklist"]) > 0)
    _, gw = graf.get("/api/my/work")
    check("My tasks: accounting decides only own requests", all(r["area_name"] == "Buchhaltung" for r in gw["decide"]), str([r["area_name"] for r in gw["decide"]]))
    check("My tasks: no foreign returns", gw["returns"] == [])

    print("Costs")
    _, report = admin.get("/api/reports")
    costs = report.get("costs")
    check("costs per month in the report", costs is not None and costs["total"] > 0 and costs["by_area"] and costs["by_item"], str(costs)[:200])
    check("costs per right from the catalogue", any(l["name"] == "Lizenz Microsoft 365 E3" and l["monthly"] > 0 for l in costs["by_item"]))
    e3 = next(c for c in admin.get("/api/catalog")[1] if c["title"] == "Lizenz Microsoft 365 E3")
    check("catalogue delivers costs", abs((e3["monthly_cost"] or 0) - 33.7) < 0.001, str(e3["monthly_cost"]))
    _, graf_report = graf.get("/api/reports")
    check("costs of visible areas only", all(l["name"] == "Buchhaltung" for l in (graf_report.get("costs") or {"by_area": []})["by_area"]))

    print("Bulk actions")
    _, roles = lang.get("/api/roles")
    trade_fair = next(r for r in roles["roles"] if r["name"] == "Messeteam")
    members = {m["person_id"] for m in trade_fair["members"]}
    persons = lang.get("/api/persons")[1]
    target = next(p for p in persons if p["id"] not in members and p["status"] in ("active", "joining") and p["my_level"] == "manage" and p["name"] != "Petra Lang")
    body = {"person_ids": [target["id"], pid["Sara Nowak"]], "role_id": trade_fair["id"], "assign": True, "reason": "Messe 2027, ganzes Team"}
    status, bulk = lang.post("/api/persons/bulk/roles", body)
    rows = {r["person_id"]: r for r in bulk.get("rows", [])}
    check("bulk action: role assigned", status == 200 and rows[target["id"]]["ok"] and bulk["done"] == 1, str(bulk)[:300])
    check("bulk action: invisible person with reason", not rows[pid["Sara Nowak"]]["ok"] and "sichtbar" in rows[pid["Sara Nowak"]]["detail"])
    status, again = lang.post("/api/persons/bulk/roles", {**body, "person_ids": [target["id"]]})
    check("bulk action: duplicate assignment is reported", status == 200 and again["failed"] == 1 and "schon" in again["rows"][0]["detail"], str(again))
    status, removed = lang.post("/api/persons/bulk/roles", {**body, "person_ids": [target["id"]], "assign": False})
    check("bulk action: role revoked", status == 200 and removed["done"] == 1, str(removed))
    status, hr_bulk = hr.post("/api/persons/bulk/roles", {**body, "person_ids": [target["id"]]})
    check("bulk action: not possible without manage", status == 200 and hr_bulk["done"] == 0 and hr_bulk["failed"] == 1)
    check("bulk action: rejected without a reason", lang.post("/api/persons/bulk/roles", {**body, "reason": ""})[0] == 422)
    check("bulk action: at most 200 people", lang.post("/api/persons/bulk/roles", {**body, "person_ids": list(range(1, 202))})[0] == 422)
    check("log records the bulk action", any(e["action"] == "rollen_massenaktion" for e in admin.get("/api/admin/audit?action=rollen_massenaktion")[1]["entries"]))

    print("Equipment")
    status, page = admin.get("/api/assets")
    assets = {a["label"]: a for a in page["assets"]}
    check("equipment from the sample data", status == 200 and {"Karte 0815", "Schlüssel Lager 1", "Laptop NB-0042"} <= set(assets), str(list(assets)))
    # Lea Hoffmann has already exited and been anonymised at this point; the card still counts as not returned.
    check("card 0815 still issued (holder anonymised)", assets["Karte 0815"]["status"] == "issued" and assets["Karte 0815"]["holder"] is not None)
    check("accounting sees no foreign equipment", all(a["area_name"] == "Buchhaltung" for a in graf.get("/api/assets")[1]["assets"]))
    hr_assets = {a["label"]: a for a in hr.get("/api/assets")[1]["assets"]}
    check("responsible group manages its equipment", hr_assets["Karte 0816"]["can_manage"] and not hr_assets.get("Laptop NB-0042", {"can_manage": False})["can_manage"])
    card = hr_assets["Karte 0816"]["id"]
    due = (today + datetime.timedelta(days=30)).isoformat()
    check("issue card", hr.post(f"/api/assets/{card}/issue", {"person_id": pid["Anna Becker"], "due_back": due, "note": "Messe"})[0] == 204)
    check("already issued: 409", hr.post(f"/api/assets/{card}/issue", {"person_id": pid["Tim Roth"]})[0] == 409)
    _, anna_assets = hr.get(f"/api/persons/{pid['Anna Becker']}/assets")
    check("issue on the person page", any(i["asset_label"] == "Karte 0816" and i["outcome"] == "" for i in anna_assets))
    laptop = assets["Laptop NB-0042"]["id"]
    check("key user may not issue devices", kaya.post(f"/api/assets/{laptop}/issue", {"person_id": pid["Anna Becker"]})[0] in (403, 404))
    check("loss only with a note", hr.post(f"/api/assets/{card}/return", {"lost": True, "note": ""})[0] == 422)
    check("take card back", hr.post(f"/api/assets/{card}/return", {"lost": False})[0] == 204)
    check("card available again", next(a for a in hr.get("/api/assets")[1]["assets"] if a["id"] == card)["status"] == "available")
    status, created = admin.post("/api/assets", {"area_id": areas["Beispiel Holding"], "kind": "key", "label": "Schlüssel Test 1", "description": "Testschrank"})
    check("create equipment", status == 201 and created["label"] == "Schlüssel Test 1", str(created))
    check("duplicate name rejected", admin.post("/api/assets", {"area_id": areas["Beispiel Holding"], "kind": "key", "label": "schlüssel test 1"})[0] == 409)
    check("key user creates nothing in the holding", kaya.post("/api/assets", {"area_id": areas["Beispiel Holding"], "kind": "key", "label": "X"})[0] == 403)

    print("Checklists")
    status, templates = admin.get("/api/admin/checklist-templates")
    check("templates from the sample data", status == 200 and sum(1 for t in templates if t["kind"] == "join" and not t.get("ask_manager")) == 4
          and sum(1 for t in templates if t.get("ask_manager")) == 3 and sum(1 for t in templates if t["kind"] == "leave") == 3)
    check("templates only for administrators", hr.get("/api/admin/checklist-templates")[0] == 403)
    _, items = admin.get("/api/checklists")
    check("return for Ben Seidel on the checklist", any(i["is_return"] and i["title"] == "Rückgabe: Schlüssel Lager 1" for i in items["items"]), str([i["title"] for i in items["items"]])[:300])
    entry = (today + datetime.timedelta(days=3)).isoformat()
    vertrieb = next(p for p in persons if p["area_name"] == "Vertrieb")["area_id"]
    status, newbie = hr.post("/api/persons", {"name": "Karla Liste", "email": "k.liste@example.com", "dept": "Vertrieb", "function": "Innendienst",
                                             "manager": "Thomas Krämer", "area_id": vertrieb, "entry_date": entry})
    check("new person for the checklist", status == 201, str(newbie))
    _, checklist = hr.get(f"/api/persons/{newbie['id']}/checklist")
    joins = [i for i in checklist if i["kind"] == "join"]
    check("entry: four items from the templates", len(joins) == 4, str([i["title"] for i in checklist]))
    laptop_item = next(i for i in joins if i["title"] == "Laptop und Zugänge vorbereiten")
    check("due date relative to the entry", laptop_item["due"] == (today + datetime.timedelta(days=0)).strftime("%d.%m.%Y"), laptop_item["due"])
    card_item = next(i for i in joins if i["title"] == "Zutrittskarte ausgeben")
    check("HR ticks off its item", card_item["can_act"] and hr.post(f"/api/checklists/{card_item['id']}", {"done": True, "note": "Karte 0816"})[0] == 204)
    check("foreign group may not tick off", graf.post(f"/api/checklists/{laptop_item['id']}", {"done": True})[0] in (403, 404))
    check("card to the new person", hr.post(f"/api/assets/{card}/issue", {"person_id": newbie["id"]})[0] == 204)
    exit_day = (today + datetime.timedelta(days=60)).isoformat()
    check("plan exit", hr.post(f"/api/persons/{newbie['id']}/exit", {"date": exit_day, "reason": "Probezeit"})[0] == 204)
    _, checklist = hr.get(f"/api/persons/{newbie['id']}/checklist")
    leaves = [i for i in checklist if i["kind"] == "leave"]
    check("exit: three items and the return of the card", len(leaves) == 4 and any(i["is_return"] and i["title"] == "Rückgabe: Karte 0816" for i in leaves), str([i["title"] for i in leaves]))
    ret = next(i for i in leaves if i["is_return"])
    check("a return cannot be reported lost without a note", hr.post(f"/api/checklists/{ret['id']}", {"done": True, "lost": True})[0] == 422)
    check("ticking off the return takes the card back", hr.post(f"/api/checklists/{ret['id']}", {"done": True})[0] == 204
          and next(a for a in hr.get("/api/assets")[1]["assets"] if a["id"] == card)["status"] == "available")
    check("cancel exit", hr.post(f"/api/persons/{newbie['id']}/exit/cancel")[0] == 204)
    _, checklist = hr.get(f"/api/persons/{newbie['id']}/checklist")
    leaves = [i for i in checklist if i["kind"] == "leave"]
    check("open exit items lapse, completed ones stay", len(leaves) == 1 and leaves[0]["done"], str([(i["title"], i["done"]) for i in leaves]))
    status, _ = admin.post("/api/admin/checklist-templates", {"kind": "join", "title": "Telefon einrichten", "group_id": None, "days": -1})
    _, checklist = hr.get(f"/api/persons/{newbie['id']}/checklist")
    check("new template applies immediately to upcoming entries", status == 201 and any(i["title"] == "Telefon einrichten" for i in checklist))
    tpl = next(t for t in admin.get("/api/admin/checklist-templates")[1] if t["title"] == "Telefon einrichten")
    check("delete template", admin.call("DELETE", f"/api/admin/checklist-templates/{tpl['id']}")[0] == 204)

    print("Import for the initial fill")
    csv_areas = "Name;Art;Gehört zu\nImport AG;Firma;\nImport Service;Bereich;Import AG\nWaise;Bereich;Gibt es nicht\n"
    status, preview = admin.post("/api/admin/import", {"kind": "areas", "csv": csv_areas, "apply": False})
    check("areas: preview", status == 200 and preview["created"] == 2 and preview["errors"] == 1 and not preview["applied"], str(preview)[:300])
    check("preview changes nothing", "Import AG" not in {a["name"] for a in admin.get("/api/admin")[1]["areas"]})
    status, applied = admin.post("/api/admin/import", {"kind": "areas", "csv": csv_areas, "apply": True})
    check("areas adopted", status == 200 and applied["applied"] and applied["created"] == 2)
    check("second import: unchanged", admin.post("/api/admin/import", {"kind": "areas", "csv": csv_areas, "apply": False})[1]["unchanged"] == 2)
    csv_catalog = "Titel;Abschnitt;System;Stufe;Risiko;Kosten\nImport Recht;Test;Dateiserver;Lesen;mittel;9,90\nCRM, Benutzer;Anwendungen;AD;Benutzer;gering;27,00\nKaputt;Test;Mainframe;Lesen;gering;\n"
    status, cat = admin.post("/api/admin/import", {"kind": "catalog", "csv": csv_catalog, "apply": True})
    rows = {r["key"]: r for r in cat.get("rows", [])}
    check("catalogue: new, changed, errors", status == 200 and rows["Import Recht"]["action"] == "neu" and rows["CRM, Benutzer"]["action"] == "geändert"
          and "Kosten" in rows["CRM, Benutzer"]["detail"] and rows["Kaputt"]["action"] == "Fehler", str(cat)[:400])
    crm = next(c for c in admin.get("/api/catalog")[1] if c["title"] == "CRM, Benutzer")
    check("catalogue: costs adopted", abs((crm["monthly_cost"] or 0) - 27.0) < 0.001, str(crm["monthly_cost"]))
    csv_roles = "Rolle;Bereich;Rechte;Abteilungen\nImport Rolle;Import Service;Import Recht|Gibt es nicht\nImport Rolle 2;Import Service;Import Recht;Service\n"
    status, rl = admin.post("/api/admin/import", {"kind": "roles", "csv": csv_roles, "apply": True})
    check("roles: unknown right is reported, valid one created", status == 200 and rl["errors"] == 1 and rl["created"] == 1, str(rl)[:300])
    role2 = next((r for r in admin.get("/api/roles")[1]["roles"] if r["name"] == "Import Rolle 2"), None)
    check("role with rule from the import", role2 is not None and role2["auto"] and len(role2["items"]) == 1, str(role2)[:200])
    check("import only for administrators", kaya.post("/api/admin/import", {"kind": "areas", "csv": csv_areas, "apply": False})[0] == 403)
    check("unknown type rejected", admin.post("/api/admin/import", {"kind": "personen", "csv": csv_areas, "apply": False})[0] == 422)

    print("API keys")
    status, made = admin.post("/api/admin/tokens", {"account_id": accounts["c.graf"], "name": "Testsystem", "scope": "read", "days": 30})
    token = made.get("token", "")
    check("key created and shown once", status == 201 and token.startswith("rgt_") and made["view"]["expires"], str(made)[:200])
    check("list shows no key", all("token" not in t for t in admin.get("/api/admin/tokens")[1]))
    api = Client(args.base, "api")
    api.headers = {"Authorization": f"Bearer {token}"}
    status, seen = api.get("/api/persons")
    check("key reads with its account's levels", status == 200 and seen and all(p["area_name"] == "Buchhaltung" for p in seen), str(status))
    check("read-only key does not write", api.post("/api/persons/bulk/roles", body)[0] == 403)
    check("administration never via key", api.get("/api/admin")[0] == 403)
    check("own account never via key", api.get("/api/me")[0] == 403 and api.get("/api/me/sessions")[0] == 403)
    status, made_w = admin.post("/api/admin/tokens", {"account_id": accounts["c.graf"], "name": "Testsystem schreibend", "scope": "write"})
    writer = Client(args.base, "api-w")
    writer.headers = {"Authorization": f"Bearer {made_w['token']}"}
    open_buha = next((r for r in graf.get("/api/requests")[1] if r["area_name"] == "Buchhaltung"), None)
    if open_buha:
        check("write key without CSRF", writer.post(f"/api/requests/{open_buha['id']}/comments", {"text": "Rückfrage über die API"})[0] in (200, 201))
    tid = made["view"]["id"]
    check("key revoked", admin.call("DELETE", f"/api/admin/tokens/{tid}")[0] == 204)
    check("revoked key no longer valid", api.get("/api/persons")[0] == 401)
    bad = Client(args.base, "falsch")
    bad.headers = {"Authorization": "Bearer rgt_falsch"}
    check("invalid key: 401", bad.get("/api/persons")[0] == 401)
    check("keys only by administrators", graf.post("/api/admin/tokens", {"account_id": accounts["c.graf"], "name": "x", "scope": "read"})[0] == 403)
    check("log: key created", any(e["action"] == "api_schluessel_angelegt" for e in admin.get("/api/admin/audit?action=api_schluessel_angelegt")[1]["entries"]))

    print("Operations and backup")
    status, raw, _ = Client(args.base, "monitor").call("GET", "/health")
    plain = json.loads(raw.decode() or "{}")
    check("/health without key: overall status only", status in (200, 503) and plain.get("status") in ("ok", "warn", "fail") and "checks" not in plain, str(plain))
    check("/health without key: no version (search for vulnerable versions)", "version" not in plain, str(plain))
    mon = Client(args.base, "monitor2")
    mon.headers = {"Authorization": "Bearer test-health-token-0123456789"}
    for _ in range(30):
        status, raw, _ = mon.call("GET", "/health")
        full = json.loads(raw.decode() or "{}")
        backup = next((c for c in full.get("checks", []) if c["name"] == "Datensicherung"), {})
        if backup.get("state") == "ok":
            break
        time.sleep(3)
    names = {c["name"]: c for c in full.get("checks", [])}
    check("/health with key: all checks", {"Datenbank", "Wartung", "Ablauf privilegierter Rechte", "Datensicherung", "Wiederherstellungstest", "Agenten"} <= set(names), str(list(names)))
    check("database and maintenance fine", names["Datenbank"]["state"] == "ok" and names["Wartung"]["state"] == "ok", str(names.get("Wartung")))
    check("backup has run", names["Datensicherung"]["state"] == "ok", str(names["Datensicherung"]))
    check("restore test successful", names["Wiederherstellungstest"]["state"] == "ok", str(names["Wiederherstellungstest"]))
    status, adm = admin.get("/api/admin/health")
    check("administration: backups visible", status == 200 and adm["backups"] and adm["backups"][0]["name"].startswith("pakt-"), str(adm.get("backups")))
    check("operations only for administrators", graf.get("/api/admin/health")[0] == 403)

    print("Language")
    check("English language on the account", graf.post("/api/me/language", {"language": "en"})[0] == 204 and graf.get("/api/me")[1]["language"] == "en")
    check("unknown language rejected", graf.post("/api/me/language", {"language": "fr"})[0] == 422)
    graf.post("/api/me/language", {"language": "de"})


# ---------------------------------------------------------------- Passkeys without a browser: small authenticator (P-256)

P256_P = 0xFFFFFFFF00000001000000000000000000000000FFFFFFFFFFFFFFFFFFFFFFFF
P256_N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551
P256_G = (0x6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296,
          0x4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5)



def siem_stats():
    try:
        with urllib.request.urlopen("http://127.0.0.1:8099/stats") as response:
            return json.loads(response.read())
    except Exception:
        return {"webhook": 0, "syslog": 0, "webhook_last": [], "syslog_last": [], "rejected": 0}


def round5(args, creds, admin, auditor, kaya, pid):
    print("Round 5: security.txt")
    status, raw, headers = Client(args.base, "anon").call("GET", "/.well-known/security.txt")
    text = raw.decode()
    check("security.txt with contact and expiry", status == 200 and "Contact: mailto:security@example.com" in text and "Expires: " in text, text)

    print("Round 5: encrypted backup")
    health = wait_for(lambda: admin.get("/api/admin/health")[1],
                      lambda h: any(c["name"] == "Verschlüsselung der Sicherung" for c in h["checks"]) and any(c["name"] == "Kopie der Sicherung" for c in h["checks"]), 90)
    checks = {c["name"]: c for c in health["checks"]}
    check("backup encrypted", checks.get("Verschlüsselung der Sicherung", {}).get("state") == "ok", str(checks.get("Verschlüsselung der Sicherung")))
    check("copy to the second target", checks.get("Kopie der Sicherung", {}).get("state") == "ok", str(checks.get("Kopie der Sicherung")))
    files = [b["name"] for b in health["backups"]]
    check("backup file with .age", any(f.endswith(".dump.age") for f in files), str(files))
    listing = subprocess.run([ENGINE, "run", "--rm", "--entrypoint", "sh", "-v", "bt-test-backups:/b:ro", "-v", "bt-test-backup-copy:/c:ro",
                              "pakt-backup", "-c", "ls /b /c"], capture_output=True, text=True).stdout
    check("master key only encrypted in the backup folder", "secret.key.age" in listing and "secret.key\n" not in listing + "\n", listing)
    newest = next(f for f in files if f.endswith(".dump.age"))
    local = str(pathlib.Path(__file__).resolve().parent.parent / ".local")
    restored = subprocess.run([ENGINE, "run", "--rm", "--entrypoint", "sh", "-v", "bt-test-backups:/b:ro", "-v", f"{local}:/k:ro",
                               "pakt-backup", "-c", f"age -d -i /k/test-backup-identity.txt /b/{newest} | pg_restore --list | grep -c 'TABLE DATA'"],
                              capture_output=True, text=True)
    check("readable with the private key", restored.returncode == 0 and int(restored.stdout.strip() or 0) > 20, restored.stdout + restored.stderr)
    wrong = subprocess.run([ENGINE, "run", "--rm", "--entrypoint", "sh", "-v", "bt-test-backups:/b:ro", "pakt-backup", "-c",
                            f"age-keygen -o /tmp/k 2>/dev/null && age -d -i /tmp/k /b/{newest} > /dev/null"], capture_output=True, text=True)
    check("not readable with a foreign key", wrong.returncode != 0, wrong.stderr)

    print("Round 5: log to the SIEM")
    stats = wait_for(siem_stats, lambda s: s["webhook"] > 50 and s["syslog"] > 50, 60)
    check("webhook receives the log", stats["webhook"] > 50, str(stats["webhook"]))
    check("syslog receives the log", stats["syslog"] > 50, str(stats["syslog"]))
    event = stats["webhook_last"][-1] if stats["webhook_last"] else {}
    check("event with hash and action", len(event.get("hash", "")) == 64 and event.get("action") and event.get("source") == "pakt", str(event))
    line = stats["syslog_last"][-1] if stats["syslog_last"] else ""
    check("syslog per RFC 5424", line.startswith("<8") and "pakt@32473" in line and ' pakt - ' in line, line[:120])
    health = admin.get("/api/admin/health")[1]
    siem = {c["name"]: c["state"] for c in health["checks"] if c["name"].startswith("SIEM")}
    check("health check shows both targets", siem == {"SIEM (Syslog)": "ok", "SIEM (Webhook)": "ok"}, str(siem))
    _, audit = admin.get("/api/admin/audit?action=protokoll_anker")
    anchors = [e for e in audit["entries"] if e["action"] == "protokoll_anker"]
    check("daily anchor in the log", len(anchors) == 1, str(len(anchors)))
    anchor_text = anchors[0]["detail"] if anchors else ""
    anchor_id = int(anchor_text.split("Eintrag ")[1].split(":")[0]) if anchors else 0
    anchor_hash = anchor_text.split(": ")[1].split(" ")[0] if anchors else ""
    check("anchor also at the SIEM", any(e.get("action") == "protokoll_anker" for e in siem_stats()["webhook_last"] + []) or stats["webhook"] > 0)
    mails = []
    for _ in range(10):
        try:
            with urllib.request.urlopen("http://127.0.0.1:8025/api/v1/messages?limit=200") as response:
                mails = json.loads(response.read()).get("messages", [])
        except Exception:
            mails = []
        if any("Anker der Protokollkette" in m.get("Subject", "") for m in mails):
            break
        time.sleep(3)
    check("anchor sent by mail", any("Anker der Protokollkette" in m.get("Subject", "") for m in mails))
    status, result = admin.post("/api/audit/anchor-check", {"id": anchor_id, "hash": anchor_hash})
    check("chain matches the anchor", status == 200 and result["ok"], str(result))
    status, result = admin.post("/api/audit/anchor-check", {"id": anchor_id, "hash": "0" * 64})
    check("wrong hash is noticed", status == 200 and not result["ok"], str(result))
    check("verify anchor only with log right", kaya.post("/api/audit/anchor-check", {"id": anchor_id, "hash": anchor_hash})[0] == 403)

    print("Round 5: re-confirmation")
    admin_id = admin_account_id(admin, "admin")
    psql(f"UPDATE sessions SET reauth_at = now() - interval '2 hours' WHERE account_id = {admin_id}")
    accounts = {a["username"]: a["id"] for a in admin.get("/api/admin")[1]["accounts"]}
    body = {"account_id": accounts["c.graf"], "name": "Nach Bestätigung", "scope": "read"}
    status, value = admin.post("/api/admin/tokens", body)
    check("critical step requires confirmation", status == 403 and value["code"] == "reauth_required", str(value))
    check("harmless steps work without", admin.get("/api/admin/tokens")[0] == 200)
    _, options = admin.get("/api/me/reauth")
    check("without second factor: password", options == {"totp": False, "passkey": False, "password": True}, str(options))
    check("wrong password rejected", admin.post("/api/me/reauth", {"password": "falsch"})[0] == 401)
    check("confirmation with password", admin.post("/api/me/reauth", {"password": creds["admin"]})[0] == 204)
    status, made = admin.post("/api/admin/tokens", body)
    check("then the step works", status == 201, str(made))
    psql(f"UPDATE sessions SET reauth_at = now() - interval '2 hours' WHERE account_id = {admin_id}")
    check("also reset two-factor", admin.post(f"/api/admin/accounts/{accounts['c.graf']}/mfa-reset")[1]["code"] == "reauth_required")
    check("also one-time password", admin.post(f"/api/admin/accounts/{accounts['c.graf']}/password")[1]["code"] == "reauth_required")
    admin.post("/api/me/reauth", {"password": creds["admin"]})
    _, audit = admin.get("/api/admin/audit?action=erneut_bestaetigt")
    check("confirmation logged", any(e["action"] == "erneut_bestaetigt" for e in audit["entries"]))

    print("Round 5: networks")
    status, value = admin.post("/api/admin/tokens", {"account_id": accounts["c.graf"], "name": "Netz falsch", "scope": "read", "networks": "10.0.0.0/8, quatsch"})
    check("invalid network rejected", status == 422 and "quatsch" in value["message"], str(value))
    status, far = admin.post("/api/admin/tokens", {"account_id": accounts["c.graf"], "name": "Nur Firmennetz", "scope": "read", "networks": "10.99.0.0/16"})
    check("key created with network", status == 201 and far["view"]["networks"] == ["10.99.0.0/16"], str(far))
    outside = Client(args.base, "netz")
    outside.headers = {"Authorization": f"Bearer {far['token']}"}
    check("key from a foreign network rejected", outside.get("/api/persons")[0] == 403)
    _, near = admin.post("/api/admin/tokens", {"account_id": accounts["c.graf"], "name": "Überall IPv4", "scope": "read", "networks": "0.0.0.0/0, ::/0"})
    inside = Client(args.base, "netz2")
    inside.headers = {"Authorization": f"Bearer {near['token']}"}
    check("key from an allowed network", inside.get("/api/persons")[0] == 200)
    status, agent_far = admin.post("/api/admin/connectors", {"name": "Agent Außenstelle", "writes": False, "networks": "10.99.0.0/16"})
    check("agent created with network", status == 201, str(agent_far))
    agent = Client(args.base, "agent")
    agent.headers = {"Authorization": f"Bearer {agent_far['token']}"}
    check("agent from a foreign network rejected", agent.get("/api/agent/tasks")[0] == 403)
    admin.patch(f"/api/admin/connectors/{agent_far['id']}", {"name": "Agent Außenstelle", "writes": False, "active": True, "networks": ""})
    check("reachable again without networks", agent.get("/api/agent/tasks")[0] == 200)
    status, value = admin.post("/api/admin/security", {"admin_networks": "10.99.0.0/16"})
    check("self-lockout prevented", status == 409 and "aussperren" in value["message"], str(value))
    status, _ = admin.post("/api/admin/security", {"admin_networks": "0.0.0.0/0, ::/0"})
    check("administration networks saved", status == 204 and admin.get("/api/admin/security")[1]["admin_networks"] == ["0.0.0.0/0", "::/0"])
    psql("UPDATE settings SET value = '10.99.0.0/16' WHERE key = 'admin_networks'")
    status, value = admin.get("/api/admin")
    check("administration locked from a foreign network", status == 403 and value["code"] == "admin_network", str(value))
    status, people = admin.get("/api/persons")
    check("other pages stay reachable, but without admin view", status == 200 and people == [], f"{status} {len(people)}")
    check("outside the networks the account does not count as admin", admin.get("/api/me")[1].get("is_admin") is False)
    run = subprocess.run([ENGINE, "exec", args.container, "/src/target/release/server", "admin-networks", "--clear"], capture_output=True, text=True)
    check("emergency exit on the command line", run.returncode == 0 and admin.get("/api/admin")[0] == 200, run.stdout + run.stderr)

    print("Round 5: passkey requirement")
    status, otp = admin.post("/api/admin/accounts", {"username": "sicher.test", "display_name": "Sicher Test", "is_admin": False})
    check("account created", status in (200, 201), str(otp))
    admin.post("/api/admin/groups", {"name": "Nur Passkey", "description": "Test", "mfa_required": False, "passkey_required": True})
    data = admin.get("/api/admin")[1]
    group = next(g for g in data["groups"] if g["name"] == "Nur Passkey")
    check("passkey requirement includes 2FA requirement", group["passkey_required"] and group["mfa_required"], str(group))
    secure_id = next(a["id"] for a in data["accounts"] if a["username"] == "sicher.test")
    admin.post(f"/api/admin/groups/{group['id']}/members", {"account_id": secure_id})
    user = Client(args.base, "sicher")
    status, value = user.post("/api/login", {"username": "sicher.test", "password": otp["password"]})
    check("without passkey to setup", status == 200 and value["next"] == "mfa_setup", str(value))
    user.csrf = value["csrf"]
    info = user.get("/api/session")[1]
    check("session reports the passkey requirement", info["passkey_only"] and info["state"] == "mfa_setup", str(info))
    status, value = user.post("/api/mfa/setup/start")
    check("authenticator app rejected", status == 403 and value["code"] == "passkey_required", str(value))
    key = Authenticator("localhost", "http://localhost:8091")
    status, options = user.post("/api/passkeys/register/start")
    check("passkey during setup", status == 200, str(options))
    status, result = user.post("/api/passkeys/register/finish", key.register(options, "Sicherheitsschlüssel"))
    check("set up, without recovery codes", status == 201 and result["codes"] == [], str(result))
    info = user.get("/api/session")[1]
    user.csrf = info["csrf"]
    check("then fully logged in", info["state"] == "full" and user.get("/api/me")[0] == 200, str(info))
    again = Client(args.base, "sicher2")
    status, value = again.post("/api/login", {"username": "sicher.test", "password": otp["password"]})
    again.csrf = value["csrf"]
    check("login requires the passkey", value["next"] == "mfa_verify" and not again.get("/api/session")[1]["mfa_totp"], str(value))
    status, value = again.post("/api/login/mfa", {"code": "123456"})
    check("code is not accepted", status == 403 and value["code"] == "passkey_required", str(value))
    status, options = again.post("/api/login/passkey/start")
    status, value = again.post("/api/login/passkey/finish", key.assert_(options, verified=False))
    check("logged in with passkey", status == 200 and value["next"] == "done", str(value))
    again.csrf = value["csrf"]
    passkeys = again.get("/api/passkeys")[1]
    check("only passkey cannot be deleted", again.delete(f"/api/passkeys/{passkeys[0]['id']}")[0] == 409)
    psql(f"UPDATE sessions SET reauth_at = now() - interval '2 hours' WHERE account_id = {secure_id}")
    _, options = again.get("/api/me/reauth")
    check("confirmation only via passkey", options == {"totp": False, "passkey": True, "password": False}, str(options))
    check("password does not count", again.post("/api/me/reauth", {"password": otp["password"]})[0] == 409)
    status, options = again.post("/api/me/reauth/passkey/start")
    check("confirmation without verification on the device rejected", again.post("/api/me/reauth/passkey", key.assert_(options, verified=False))[0] == 401)
    status, options = again.post("/api/me/reauth/passkey/start")
    check("confirmation with passkey", again.post("/api/me/reauth/passkey", key.assert_(options))[0] == 204)
    # Existing session without passkey: after the requirement is switched on, confirm again with a passkey.
    psql(f"UPDATE sessions SET passkey = false WHERE account_id = {secure_id}")
    status, value = again.get("/api/me")
    check("session without passkey must confirm", status == 401 and value["code"] == "mfa_pending", str(value))

    print("Round 5: four eyes")
    status, _ = admin.patch(f"/api/admin/accounts/{accounts['pruefer']}", {"is_admin": True})
    check("with only one administrator immediately", status == 204 and next(a for a in admin.get("/api/admin")[1]["accounts"] if a["username"] == "pruefer")["is_admin"])
    status, outcome = admin.patch(f"/api/admin/accounts/{accounts['e.kaya']}", {"is_admin": True})
    check("second administrator: waits for confirmation", status == 202 and outcome["pending"], str(outcome))
    check("no administrator yet", not next(a for a in admin.get("/api/admin")[1]["accounts"] if a["username"] == "e.kaya")["is_admin"])
    check("duplicate request rejected", admin.patch(f"/api/admin/accounts/{accounts['e.kaya']}", {"is_admin": True})[0] == 409)
    _, page = admin.get("/api/admin/changes")
    change = next(c for c in page["open"] if c["kind"] == "make_admin")
    check("own request cannot be confirmed", admin.post(f"/api/admin/changes/{change['id']}/approve")[0] == 403)
    _, work = auditor.get("/api/my/work")
    check("in My tasks of the other administrator", any(c["id"] == change["id"] for c in work["admin_changes"]), str(work.get("admin_changes")))
    _, notes = auditor.get("/api/notifications")
    check("notification to the other administrator", any("Bestätigung" in n["subject"] for n in notes["items"]))
    status, _ = auditor.post(f"/api/admin/changes/{change['id']}/approve")
    check("second administrator confirms", status == 204 and next(a for a in admin.get("/api/admin")[1]["accounts"] if a["username"] == "e.kaya")["is_admin"])
    lead_group = next(g for g in admin.get("/api/admin")[1]["groups"] if g["mfa_required"] and not g["passkey_required"])
    status, outcome = admin.patch(f"/api/admin/groups/{lead_group['id']}", {"name": lead_group["name"], "description": lead_group["description"], "mfa_required": False, "passkey_required": False})
    check("switching off the 2FA requirement waits", status == 202 and next(g for g in admin.get("/api/admin")[1]["groups"] if g["id"] == lead_group["id"])["mfa_required"], str(outcome))
    status, value = admin.patch(f"/api/admin/groups/{group['id']}", {"name": "Nur Passkey", "description": "Test", "mfa_required": True, "passkey_required": True})
    check("tightening and renaming apply immediately", status == 204, str(value))
    mfa_change = next(c for c in admin.get("/api/admin/changes")[1]["open"] if c["kind"] == "mfa_off")
    check("rejecting only with a reason", auditor.post(f"/api/admin/changes/{mfa_change['id']}/reject", {"note": ""})[0] == 422)
    check("rejected", auditor.post(f"/api/admin/changes/{mfa_change['id']}/reject", {"note": "Führungskräfte brauchen 2FA"})[0] == 204)
    check("2FA stays mandatory", next(g for g in admin.get("/api/admin")[1]["groups"] if g["id"] == lead_group["id"])["mfa_required"])
    status, outcome = admin.post("/api/privacy/settings", {"retention_months": 36, "audit_retention_months": 120, "notification_retention_months": 12, "unused_days": 120})
    check("retention periods wait for confirmation", status == 202 and outcome["pending"], str(outcome))
    retention = next(c for c in admin.get("/api/admin/changes")[1]["open"] if c["kind"] == "retention")
    check("withdrawn by oneself", admin.post(f"/api/admin/changes/{retention['id']}/reject", {"note": ""})[0] == 204)
    _, page = admin.get("/api/admin/changes")
    states = {c["kind"]: c["status"] for c in page["recent"]}
    check("history with all decisions", states.get("make_admin") == "approved" and states.get("mfa_off") == "rejected" and states.get("retention") == "withdrawn", str(states))
    status, outcome = admin.patch(f"/api/admin/accounts/{accounts['pruefer']}", {"is_admin": False})
    revoke = next(c for c in admin.get("/api/admin/changes")[1]["open"] if c["kind"] == "revoke_admin")
    check("person concerned does not confirm themselves", auditor.post(f"/api/admin/changes/{revoke['id']}/approve")[0] == 403)
    check("third administrator confirms the revocation", kaya.post(f"/api/admin/changes/{revoke['id']}/approve")[0] == 204
          and not next(a for a in admin.get("/api/admin")[1]["accounts"] if a["username"] == "pruefer")["is_admin"])
    _, audit = admin.get("/api/admin/audit?action=aenderung_bestaetigt")
    check("confirmations logged", sum(1 for e in audit["entries"] if e["action"] == "aenderung_bestaetigt") == 2)

    print("Round 5: tampering is noticed")
    psql(f"UPDATE audit SET detail = detail || ' (geändert)' WHERE id = {anchor_id + 1}")
    status, result = admin.post("/api/audit/anchor-check", {"id": anchor_id, "hash": anchor_hash})
    check("later change after the anchor detected", status == 200 and not result["ok"] and str(anchor_id + 1) in result["message"], str(result))



def ecdsa_verify(public_xy, message, der):
    """Verify ECDSA P-256 with SHA-256 (public key as X||Y, signature in DER format)."""
    def read_int(data, pos):
        assert data[pos] == 0x02
        length = data[pos + 1]
        return int.from_bytes(data[pos + 2:pos + 2 + length], "big"), pos + 2 + length
    pos = 2 if der[1] < 0x80 else 2 + (der[1] & 0x7f)
    r, pos = read_int(der, pos)
    s, _ = read_int(der, pos)
    if not (0 < r < P256_N and 0 < s < P256_N):
        return False
    q = (int.from_bytes(public_xy[:32], "big"), int.from_bytes(public_xy[32:], "big"))
    e = int.from_bytes(hashlib.sha256(message).digest(), "big")
    w = pow(s, P256_N - 2, P256_N)
    point = ec_add(ec_mul(e * w % P256_N), ec_mul(r * w % P256_N, q))
    return point is not None and point[0] % P256_N == r


def post_raw(client, path, body):
    status, raw_body, headers = client.call("POST", path, body)
    return status, raw_body, headers


def mailbox():
    try:
        with urllib.request.urlopen("http://127.0.0.1:8025/api/v1/messages?limit=200") as response:
            return json.loads(response.read()).get("messages", [])
    except Exception:
        return []


def round7a(args, admin, kraemer, lang, kaya, hr, auditor, pid, cid):
    """Before the agent and login tests: needs the complete sample data."""
    import io
    import zipfile
    import xml.etree.ElementTree as ET

    print("Round 7: folder tree with access paths")
    status, tree = admin.get("/api/sync/folders")
    nodes = {n["path"]: n for n in tree["folders"]}
    check("tree with share and folders", status == 200 and "\\\\fs01\\Daten" in nodes and nodes["\\\\fs01\\Daten\\Vertrieb"]["parent"] == "\\\\fs01\\Daten" and nodes["\\\\fs01\\Daten\\Vertrieb"]["depth"] == 1, str(list(nodes))[:300])
    check("intermediate level added, not reported", not nodes["\\\\fs01\\Daten"]["listed"] and nodes["\\\\fs01\\Daten\\Vertrieb"]["listed"])
    check("wide groups recognised", nodes["\\\\fs01\\Scans"]["everyone"] and nodes["\\\\fs01\\Scans"]["findings"] >= 1, str(nodes["\\\\fs01\\Scans"]))
    status, detail = admin.get("/api/sync/folder?path=" + urllib.request.quote("\\\\fs01\\Daten\\Vertrieb"))
    elif_k = next((p for p in detail["people"] if p["name"] == "Elif Kaya"), None)
    check("access path via nested groups", status == 200 and elif_k and any(p["steps"] == ["DL_FS_Vertrieb_M", "GG_Vertrieb"] for p in elif_k["paths"]), str(elif_k))
    check("level and coverage", elif_k and elif_k["level"] == "Ändern" and elif_k["covered"], str(elif_k))
    status, detail = admin.get("/api/sync/folder?path=" + urllib.request.quote("\\\\fs01\\Daten\\Marketing"))
    lea = next((p for p in detail["people"] if p["login"] == "lhoffmann"), None)
    check("direct entry in the ACL", lea and any(p["steps"] == ["direkt in der ACL"] for p in lea["paths"]), str(lea))
    status, mine = admin.get(f"/api/sync/folders?person={pid['Anna Becker']}")
    paths = {n["path"] for n in mine["folders"] if n["listed"]}
    check("only folders of one person", "\\\\fs01\\Daten\\Vertrieb" in paths and "\\\\fs01\\Daten\\Buchhaltung" not in paths, str(paths))
    check("no insight without the top-level company", kraemer.get("/api/sync/folders")[0] == 403 and kraemer.get("/api/sync/folder?path=x")[0] == 403)
    check("unknown folder 404", admin.get("/api/sync/folder?path=unbekannt")[0] == 404)

    print("Round 7: catalogue with cart")
    status, shop = kraemer.get(f"/api/shop/{pid['Elif Kaya']}")
    items = {i["title"]: i for i in shop["items"]}
    check("catalogue for a person", status == 200 and shop["person"]["name"] == "Elif Kaya" and "Rolle Messeteam" in items and "Ordner Finanzen, ändern" in items, str(len(items)))
    check("status per entry", items["Ordner Vertrieb, ändern"]["state"] == "held" and "Rolle Vertrieb" in items["Ordner Vertrieb, ändern"]["held_via"], str(items["Ordner Vertrieb, ändern"]))
    check("team and approval chain", items["Ordner Vertrieb, ändern"]["peers"] >= 1 and items["Ordner Finanzen, ändern"]["steps"], str(items["Ordner Finanzen, ändern"]["steps"]))
    check("type in the shop: roles without, rights with type", items["Rolle Messeteam"].get("kind") is None and items["Ordner Finanzen, ändern"].get("kind") == "folder",
          str((items["Rolle Messeteam"].get("kind"), items["Ordner Finanzen, ändern"].get("kind"))))
    _, elif_detail = kraemer.get(f"/api/persons/{pid['Elif Kaya']}")
    check("type on the rights of the person page", elif_detail["grants"] and all(g.get("kind") for g in elif_detail["grants"]), str([g.get("kind") for g in elif_detail["grants"]]))
    check("team colleagues with keys", any(c["name"] == "Thomas Krämer" and c["keys"] for c in shop["colleagues"]), str([c["name"] for c in shop["colleagues"]]))
    check("foreign area 404, without level 403", kaya.get(f"/api/shop/{pid['Tim Roth']}")[0] == 404 and auditor.get(f"/api/shop/{pid['Elif Kaya']}")[0] == 403)
    admin.post("/api/admin/conflicts", {"a_id": cid["CRM, Benutzer"], "b_id": cid["Ordner Marketing, lesen"], "reason": "Testregel Warenkorb"})
    lh = pid["Markus Schulz"]
    status, result = hr.post("/api/shop/check", {"person_id": lh, "items": [{"catalog_id": cid["CRM, Benutzer"]}, {"catalog_id": cid["Ordner Marketing, lesen"]}]})
    check("conflict within the cart", status == 200 and len(result["conflicts"]) == 1 and not result["conflicts"][0]["a"]["held"] and result["conflicts"][0]["a"]["key"].startswith("c"), str(result))
    check("two direct items cannot be requested as an exception", result["conflicts"][0]["exception_allowed"] is False)
    status, result = hr.post("/api/shop/check", {"person_id": pid["Tim Roth"], "items": [{"catalog_id": cid["ERP · Zahlungen freigeben"]}]})
    check("conflict with an existing right permits an explicit request", result["conflicts"][0]["exception_allowed"] is True)
    side = next(s for c in result["conflicts"] for s in (c["a"], c["b"]) if s["held"])
    check("conflict with a right from a role: cannot be given up", side["title"] == "ERP · Buchungen erfassen" and not side["removable"] and "Rolle" in side["via"], str(side))
    crm = {"catalog_id": cid["CRM, Benutzer"]}
    status, result = hr.post("/api/shop/check", {"person_id": lh, "items": [crm, {"catalog_id": cid["Ordner Marketing, lesen"]}]})
    check("cart cost: price of the CRM, folder without a price", result.get("cost") == {"monthly": 25.0, "unpriced": 1}, str(result.get("cost")))
    sales = next(r for r in admin.get("/api/roles")[1]["roles"] if any(i["title"] == "ERP · Aufträge erfassen" for i in r["items"]))
    _, alone = hr.post("/api/shop/check", {"person_id": lh, "items": [{"role_id": sales["id"]}]})
    _, both = hr.post("/api/shop/check", {"person_id": lh, "items": [{"role_id": sales["id"]}, {"catalog_id": cid["ERP · Aufträge erfassen"]}]})
    check("cart cost: contents of a role count, twice in the cart costs once", alone["cost"]["monthly"] >= 18 and alone["cost"] == both["cost"], str((alone.get("cost"), both.get("cost"))))
    admin.post(f"/api/persons/{lh}/grants", {"catalog_id": cid["CRM, Benutzer"], "reason": "für den Warenkorbtest"})
    body = {"person_id": lh, "items": [{"catalog_id": cid["Ordner Marketing, lesen"]}], "reason": "Projekt Katalog", "valid_until": iso_in(60), "strict": True}
    status, value = hr.post("/api/requests/batch", body)
    check("open conflict is not submitted", status == 409 and value["code"] == "sod_conflict", str(value))
    status, result = hr.post("/api/shop/check", {"person_id": lh, "items": body["items"], "give_up": [cid["CRM, Benutzer"]]})
    check("with giving up no conflict any more", status == 200 and result["conflicts"] == [], str(result))
    check("cart cost: giving up saves money", result.get("cost") == {"monthly": -25.0, "unpriced": 1}, str(result.get("cost")))
    status, made = hr.post("/api/requests/batch", dict(body, give_up=[cid["CRM, Benutzer"]]))
    check("request with giving up: revocation first, same number", status == 201 and [m["change"] for m in made] == ["revoke", "grant"] and made[0]["batch_id"] == made[1]["batch_id"], str(made)[:300])
    for m in made:
        hr.post(f"/api/requests/{m['id']}/withdraw")
    status, made = hr.post("/api/requests/batch", dict(body, accept_conflicts=True))
    check("deliberately requested as an exception", status == 201 and "Testregel" in made[0]["conflict"], str(made)[:200])
    hr.post(f"/api/requests/{made[0]['id']}/withdraw")

    print("Round 7: recertification with recommendation and 'don't know'")
    psql(f"UPDATE directory_accounts SET last_logon = now() - interval '200 days' WHERE person_id = {pid['Anna Becker']}")
    admin.post(f"/api/persons/{pid['Anna Becker']}/grants", {"catalog_id": cid["Team Messe"], "reason": "für die Empfehlung"})
    due = iso_in(20)
    status, review = kraemer.post("/api/reviews", {"area_id": next(a["id"] for a in kraemer.get("/api/me")[1]["areas"] if a["name"] == "Beispiel Vertrieb GmbH"), "title": "Empfehlungen Runde 7", "due_date": due})
    _, detail = kraemer.get(f"/api/reviews/{review['id']}")
    advised = [i for i in detail["items"] if i["advice"] is not None]
    anna_items = [i for i in detail["items"] if i["person_name"] == "Anna Becker" and i["advice"] is False]
    check("revoke recommendation with reason", anna_items and "ungenutzt" in anna_items[0]["advice_text"], str([(i["what"], i["advice"], i["advice_text"]) for i in detail["items"]])[:400])
    own = [i for i in detail["items"] if i["person_name"] == "Thomas Krämer"]
    check("own entries cannot be decided", all(not i["can_decide"] for i in own), str(own)[:200])
    status, result = kraemer.post(f"/api/reviews/{review['id']}/advice", {"items": [anna_items[0]["id"]] + [i["id"] for i in own] + [99999999]})
    check("recommendations adopted, unsuitable ones skipped", status == 200 and result["revoked"] == 1 and result["skipped"] == len(own) + 1, str(result))
    _, after = kraemer.get(f"/api/reviews/{review['id']}")
    done = next(i for i in after["items"] if i["id"] == anna_items[0]["id"])
    check("revoked with recommendation as note", done["keep"] is False and done["note"].startswith("Empfehlung: "), str(done))
    open_item = next(i for i in after["items"] if i["keep"] is None and i["can_decide"])
    status, options = kraemer.get(f"/api/reviews/{review['id']}/items/{open_item['id']}/forward")
    check("suggestions for passing on, never oneself", status == 200 and options["options"] and all(o["name"] != "Thomas Krämer" for o in options["options"]), str(options))
    status, _ = kraemer.post(f"/api/reviews/{review['id']}/items/{open_item['id']}/forward", {"note": "kenne die Aufgabe nicht"})
    _, after = kraemer.get(f"/api/reviews/{review['id']}")
    moved = next(i for i in after["items"] if i["id"] == open_item["id"])
    check("passed on with note", status == 204 and moved["reviewer_name"] == options["next"] and moved["forwarded_by"] == "Thomas Krämer" and moved["forward_note"] == "kenne die Aufgabe nicht" and not moved["can_decide"], str(moved))
    check("then the other person decides", kraemer.post(f"/api/reviews/{review['id']}/items/{open_item['id']}", {"keep": True})[0] == 403)
    check("foreign account as target rejected", admin.post(f"/api/reviews/{review['id']}/items/{open_item['id']}/forward", {"account_id": admin_account_id(admin, "datenschutz")})[0] == 422)
    psql(f"UPDATE review_items SET forwards = 3 WHERE id = {open_item['id']}")
    check("after three hand-overs someone must decide", admin.post(f"/api/reviews/{review['id']}/items/{open_item['id']}/forward", {})[0] == 409)
    check("auditor without level adopts nothing", auditor.post(f"/api/reviews/{review['id']}/advice", {"items": [i["id"] for i in advised]})[1].get("revoked", 0) == 0)
    _, log = admin.get("/api/admin/audit?action=rezertifizierung_weitergegeben")
    check("hand-over logged", log["total"] >= 1, str(log["total"]))

    check("recertification completed", kraemer.post(f"/api/reviews/{review['id']}/close")[0] == 204)

    print("Round 7: views and export")
    check("view saved", kraemer.post("/api/views", {"page": "personen", "name": "Austritte", "filters": {"status": "leaving", "bereich": "Vertrieb"}, "shared": "private"})[0] == 204)
    _, page = kraemer.get("/api/views?page=personen")
    view = page["views"][0]
    check("own view with filters", view["own"] and view["filters"] == {"status": "leaving", "bereich": "Vertrieb"}, str(view))
    check("nobody else sees a private view", lang.get("/api/views?page=personen")[1]["views"] == [] and admin.get("/api/views?page=personen")[1]["views"] == [])
    group = next(g for g in page["groups"] if g["name"] == "Führungskräfte")
    check("shared with the own account group", kraemer.post("/api/views", {"page": "personen", "name": "Austritte", "filters": {"status": "leaving"}, "shared": "group", "group_id": group["id"]})[0] == 204)
    shared = lang.get("/api/views?page=personen")[1]["views"]
    check("group sees it, others do not", len(shared) == 1 and not shared[0]["own"] and shared[0]["by"] == "Thomas Krämer" and kaya.get("/api/views?page=personen")[1]["views"] == [], str(shared))
    check("foreign group rejected", kaya.post("/api/views", {"page": "personen", "name": "Fremd", "filters": {}, "shared": "group", "group_id": group["id"]})[0] == 403)
    check("others do not delete it", lang.delete(f"/api/views/{view['id']}")[0] == 404)
    check("unknown page and broken filters rejected", kraemer.post("/api/views", {"page": "geheim", "name": "xx", "filters": {}, "shared": "private"})[0] == 422
          and kraemer.post("/api/views", {"page": "personen", "name": "xx", "filters": {"A B": "x"}, "shared": "private"})[0] == 422)
    check("view deleted", kraemer.delete(f"/api/views/{view['id']}")[0] == 204)
    export = {"list": "Personen", "filters": "status: leaving", "columns": ["Name", "Notiz"], "rows": [["Anna Becker", "=HYPERLINK(\"http://x\")"], ["Jörg <Ö> & Co", "a;b\"c"]]}
    status, data, headers = post_raw(kraemer, "/api/export", dict(export, format="csv"))
    text = data.decode("utf-8-sig") if status == 200 else ""
    check("CSV with defused formula", status == 200 and "\"'=HYPERLINK" in text and "filename=\"personen-" in headers.get("content-disposition", ""), text[:200])
    status, data, headers = post_raw(kraemer, "/api/export", dict(export, format="xlsx"))
    book = zipfile.ZipFile(io.BytesIO(data)) if status == 200 else None
    check("Excel file is a valid ZIP", book is not None and book.testzip() is None and "xl/worksheets/sheet1.xml" in book.namelist())
    sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
    ns = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
    texts = [t.text for t in sheet.iter(f"{ns}t")]
    check("content as text, never as a formula", texts == ["Name", "Notiz", "Anna Becker", "=HYPERLINK(\"http://x\")", "Jörg <Ö> & Co", "a;b\"c"] and not list(sheet.iter(f"{ns}f")), str(texts))
    check("too many columns and wrong rows rejected", kraemer.post("/api/export", dict(export, format="csv", columns=["x"] * 41, rows=[]))[0] == 422
          and kraemer.post("/api/export", dict(export, format="csv", rows=[["nur eine"]]))[0] == 422)
    check("unknown format rejected", kraemer.post("/api/export", dict(export, format="exe"))[0] == 422)
    _, log = admin.get("/api/admin/audit?action=liste_exportiert")
    check("export logged with filters", log["total"] >= 2 and "status: leaving" in json.dumps(log, ensure_ascii=False), str(log["total"]))
    check("no export without login", Client(args.base, "x").post("/api/export", dict(export, format="csv"))[0] == 401)


def round7(args, admin, lang):
    import io
    import os
    import tempfile
    import zipfile

    print("Round 7: settings in the app")
    status, page = admin.get("/api/admin/settings")
    sections = {s["key"]: s for s in page["sections"]}
    check("five sections", status == 200 and list(sections) == ["mail", "teams", "ticket", "microsoft", "fristen"], str(list(sections)))
    check("recognised from environment variables", sections["mail"]["source"] == "env" and sections["mail"]["values"]["host"] == "mailpit" and sections["ticket"]["values"]["kind"] == "jira", str(sections["mail"]))
    check("secrets never in the response", "testtoken" not in json.dumps(page) and "geheim" not in json.dumps(page) and sections["ticket"]["secrets"] == {"token": True}, str(sections["ticket"]))
    check("administrators only", lang.get("/api/admin/settings")[0] == 403)
    ticket_values = {"kind": "jira", "url": "http://bt-test-tickets:8080", "user": "pakt", "queue": "IAM", "table": ""}
    status, result = admin.post("/api/admin/settings/ticket/test", {"values": ticket_values, "secrets": {}})
    check("ticket system checked, stored token used", status == 200 and result["ok"], str(result))
    status, result = admin.post("/api/admin/settings/ticket/test", {"values": dict(ticket_values), "secrets": {"token": "falsch"}})
    check("wrong token is noticed", status == 200 and not result["ok"], str(result))
    status, value = admin.post("/api/admin/settings/ticket", {"values": dict(ticket_values, url="http://bt-test-siem:8080"), "secrets": {}})
    check("another target requires the secret again", status == 422 and "neu eingeben" in value["message"], str(value))
    check("http to the outside rejected", admin.post("/api/admin/settings/ticket", {"values": dict(ticket_values, url="http://jira.example.com"), "secrets": {"token": "x"}})[0] == 422)
    check("ticket system saved", admin.post("/api/admin/settings/ticket", {"values": ticket_values, "secrets": {}})[0] == 204)
    stored = psql_value("SELECT data::text || ' ' || encode(secrets, 'escape') FROM config_sections WHERE section = 'ticket'")
    check("secret encrypted in the database", "jira" in stored and "testtoken" not in stored, stored[:120])
    sections = {s["key"]: s for s in admin.get("/api/admin/settings")[1]["sections"]}
    check("now maintained in the app", sections["ticket"]["source"] == "db" and sections["ticket"]["updated_by"] == "Administrator", str(sections["ticket"]))
    check("connections show the ticket system further", "bt-test-tickets" in admin.get("/api/admin/integrations")[1]["ticket"])
    check("back to environment variables", admin.delete("/api/admin/settings/ticket")[0] == 204 and {s["key"]: s for s in admin.get("/api/admin/settings")[1]["sections"]}["ticket"]["source"] == "env")
    check("going back twice is not possible", admin.delete("/api/admin/settings/ticket")[0] == 409)
    mail_values = {"host": "mailpit", "port": "1025", "security": "none", "user": "", "from": "pakt-neu@example.com"}
    status, result = admin.post("/api/admin/settings/mail/test", {"values": mail_values, "secrets": {}, "to": "probe@example.com"})
    check("test mail sent", status == 200 and result["ok"], str(result))
    mails = wait_for(mailbox, lambda list_: any(any(t["Address"] == "probe@example.com" for t in m["To"]) for m in list_), 15)
    probe = next((m for m in mails if any(t["Address"] == "probe@example.com" for t in m["To"])), {})
    check("test mail arrives with new sender", probe.get("From", {}).get("Address") == "pakt-neu@example.com", str(probe)[:200])
    status, result = admin.post("/api/admin/settings/mail/test", {"values": dict(mail_values, host="gibt-es-nicht"), "secrets": {}, "to": ""})
    check("unreachable mail server reported", status == 200 and not result["ok"], str(result))
    check("invalid sender rejected", admin.post("/api/admin/settings/mail", {"values": dict(mail_values, **{"from": "kein absender"}), "secrets": {}})[0] == 422)
    status, result = admin.post("/api/admin/settings/microsoft/test", {"values": {"issuer": "http://bt-test-oidc:8080/entra", "client_id": "pakt-test", "link_email": "1"}, "secrets": {}})
    check("tenant checked", status == 200 and result["ok"] and "Schlüssel" in result["message"], str(result))
    check("deadlines in the right order", admin.post("/api/admin/settings/fristen", {"values": {"remind_days": "7", "escalate_days": "3", "unused_days": "90"}, "secrets": {}})[0] == 422)
    check("deadlines saved", admin.post("/api/admin/settings/fristen", {"values": {"remind_days": "4", "escalate_days": "9", "unused_days": "90"}, "secrets": {}})[0] == 204)
    _, log = admin.get("/api/admin/audit?action=einstellung_geaendert")
    check("changes logged, without secrets", log["total"] >= 2 and "testtoken" not in json.dumps(log), str(log["total"]))
    psql("UPDATE sessions SET reauth_at = now() - interval '2 hours' WHERE account_id = (SELECT id FROM accounts WHERE username = 'admin')")
    status, value = admin.post("/api/admin/settings/fristen", {"values": {"remind_days": "3", "escalate_days": "7", "unused_days": "90"}, "secrets": {}})
    check("saving requires re-confirmation", status == 403 and value["code"] == "reauth_required", str(value))
    psql("UPDATE sessions SET reauth_at = now()")
    admin.delete("/api/admin/settings/fristen")

    print("Round 7: setup and self-check")
    status, progress = admin.get("/api/admin/setup")
    steps = {s["key"]: s for s in progress["steps"]}
    check("progress with steps", status == 200 and 0 < progress["percent"] < 100 and steps["mail"]["done"] and not steps["https"]["done"], str(progress["percent"]))
    check("sample data as open step", not steps["demo"]["done"] and steps["microsoft"]["optional"], str(steps["persons"]))
    check("hide and show again", admin.post("/api/admin/setup", {"dismissed": True})[0] == 204 and admin.get("/api/admin/setup")[1]["dismissed"] and admin.post("/api/admin/setup", {"dismissed": False})[0] == 204)
    check("setup only for administrators", lang.get("/api/admin/setup")[0] == 403)
    status, report = admin.post("/api/admin/selfcheck")
    found = {c["name"]: c for c in report["checks"]}
    check("self-check with six groups", status == 200 and [g for i, g in enumerate([c["group"] for c in report["checks"]]) if i == 0 or g != report["checks"][i - 1]["group"]]
          == ["System", "Anbindungen", "Datenbank", "Datensicherung", "Konten", "Betrieb"], str([c["group"] for c in report["checks"]]))
    check("HTTPS missing in the test instance", report["status"] == "fail" and found["HTTPS"]["state"] == "fail" and found["HTTPS"]["hint"], str(found.get("HTTPS")))
    check("database role, log and RLS fine", all(found[n]["state"] == "ok" for n in ("Betriebsrolle", "Protokoll und Personen", "Row-Level Security", "Protokollkette", "Uhrzeit")), str({n: found[n]["state"] for n in ("Betriebsrolle", "Protokoll und Personen", "Row-Level Security", "Protokollkette", "Uhrzeit")}))
    check("mail and ticket system reachable", found["Mailserver"]["state"] == "ok" and found["Ticketsystem"]["state"] == "ok" and found["Anmeldung mit Microsoft"]["state"] == "ok", str(found["Mailserver"]))
    check("initial passwords, credentials file and sample data reported", found["Startpasswörter"]["state"] == "warn" and found["Zugangsdateien"]["state"] == "warn" and found["Beispieldaten"]["state"] == "warn", str(found["Startpasswörter"]))
    check("backup and restore included", found["Datensicherung"]["state"] == "ok" and found["Wiederherstellungstest"]["state"] == "ok", str(found["Datensicherung"]))
    run = subprocess.run([ENGINE, "exec", args.container, "/src/target/release/server", "self-check"], capture_output=True, text=True, encoding="utf-8", errors="replace")
    check("same report on the command line, exit 1", run.returncode == 1 and "Betriebsrolle" in run.stdout and "FEHLER" in run.stdout, run.stdout[-300:] + run.stderr[-200:])

    print("Round 7: release channels")
    # After a restart the service fetches the feed only after a few seconds (updates::spawn).
    info = wait_for(lambda: admin.get("/api/admin/version")[1], lambda v: v.get("latest"), 30)
    check("stable is preset, preview stays invisible", info["channel"] == "stable" and info["latest"] == V["next"] and V["preview"] not in [r["version"] for r in info["pending"]], str(info["latest"]))
    check("support period of the installed version", info["support"] == "ok" and info["supported_until"] == "2027-11-30", str((info["support"], info["supported_until"])))
    check("security update of the own series", info["branch_fix"] == V["fix"], str(info["branch_fix"]))
    check("channel switched", admin.post("/api/admin/channel", {"channel": "preview"})[0] == 204)
    info = admin.get("/api/admin/version")[1]
    check("preview shows the newer version", info["latest"] == V["preview"] and any(r["channel"] == "preview" for r in info["pending"]), str(info["latest"]))
    check("unknown channel rejected", admin.post("/api/admin/channel", {"channel": "nacht"})[0] == 422)
    admin.post("/api/admin/channel", {"channel": "stable"})
    for which, wanted in (("stable", V["next"]), ("preview", V["preview"]), ("security", V["fix"])):
        run = subprocess.run([ENGINE, "exec", args.container, "/src/target/release/server", "latest-version", which], capture_output=True, text=True)
        check(f"command line: latest version {which}", run.returncode == 0 and run.stdout.strip().splitlines()[-1] == wanted, run.stdout + run.stderr)

    print("Round 7: agent with one-time code")
    status, made = admin.post("/api/admin/connectors", {"name": "Agent Einmal-Code", "writes": False, "enroll": True})
    check("code instead of key", status == 201 and made["token"] == "" and len(made["code"]) == 19 and made["expires"], str(made))
    anon = Client(args.base, "enroll")
    check("wrong code rejected", anon.post("/api/agent/enroll", {"code": "AAAA-BBBB-CCCC-DDDD"})[0] == 401)
    status, enrolled = anon.post("/api/agent/enroll", {"code": made["code"].lower().replace("-", " "), "host": "srv-neu"})
    check("code exchanged for key (spelling irrelevant)", status == 200 and enrolled["token"].startswith("rga_") and enrolled["name"] == "Agent Einmal-Code", str(status))
    check("code only valid once", anon.post("/api/agent/enroll", {"code": made["code"]})[0] == 401)
    agent = Client(args.base, "agent")
    agent.headers = {"Authorization": f"Bearer {enrolled['token']}", "User-Agent": "pakt-agent/1.2"}
    check("key valid", agent.get("/api/agent/update")[0] == 200)
    _, again = admin.post(f"/api/admin/connectors/{made['id']}/code")
    psql("UPDATE connector_enrollments SET expires_at = now() - interval '1 minute' WHERE used_at IS NULL")
    check("expired code rejected", anon.post("/api/agent/enroll", {"code": again["code"]})[0] == 401)
    check("previous key stays valid until the new code is redeemed", agent.get("/api/agent/update")[0] == 200)
    codes = [admin.post(f"/api/admin/connectors/{made['id']}/code")[1]["code"] for _ in range(2)]
    psql("DELETE FROM login_failures")
    check("only the last code is valid", anon.post("/api/agent/enroll", {"code": codes[0]})[0] == 401)
    check("codes stored only as hash", codes[1].replace("-", "") not in psql_value("SELECT string_agg(code_hash, ' ') FROM connector_enrollments"))
    for _ in range(6):
        anon.post("/api/agent/enroll", {"code": "AAAA-BBBB-CCCC-DDDD"})
    check("guessing is throttled", anon.post("/api/agent/enroll", {"code": codes[1]})[0] == 429)
    psql("DELETE FROM login_failures")
    status, package, headers = admin.call("GET", "/api/admin/agent-package")
    names = zipfile.ZipFile(io.BytesIO(package)).namelist() if status == 200 else []
    check("installation package as ZIP", status == 200 and set(names) == {"pakt-agent.ps1", "pakt-agent.ps1.sig", "pakt-agent-install.ps1", "pakt-agent-install.ps1.sig", "update-key.txt", "agent.json", "LIESMICH.txt"}, str(names))
    check("package only for administrators", lang.call("GET", "/api/admin/agent-package")[0] == 403)
    work = tempfile.mkdtemp(prefix="pakt-paket-")
    zipfile.ZipFile(io.BytesIO(package)).extractall(work)
    cfg = json.loads(pathlib.Path(work, "agent.json").read_text(encoding="utf-8"))
    check("configuration prepared, without key", cfg["url"] == args.base and cfg["updateKey"] and "token" not in cfg, str(list(cfg)))
    if AGENT_RUNS:
        target = os.path.join(work, "ziel")
        install = powershell([os.path.join(work, "pakt-agent-install.ps1"), "-Ziel", target, "-OhneAufgabe", "-Code"])
        run = subprocess.run(install + [codes[1]], capture_output=True, text=True, encoding="utf-8", errors="replace")
        token_file = pathlib.Path(target, "agent-token.txt")
        check("installation registers the agent", run.returncode == 0 and token_file.exists() and token_file.read_text().startswith("rga_"), (run.stdout + run.stderr)[-600:])
        acl = subprocess.run(["icacls", str(token_file)], capture_output=True, text=True, errors="replace").stdout
        check("key file not readable by everyone", "Jeder" not in acl and "Everyone" not in acl and "Benutzer:" not in acl.replace("Authentifizierte Benutzer:", "X"), acl[:300])
        script = pathlib.Path(work, "pakt-agent.ps1")
        script.write_bytes(script.read_bytes() + b"# manipuliert")
        run = subprocess.run(install + [codes[1]], capture_output=True, text=True, encoding="utf-8", errors="replace")
        check("modified package is rejected", run.returncode != 0 and "Signatur" in (run.stdout + run.stderr), (run.stdout + run.stderr)[-300:])
    else:
        print("  --   skipped: installation of the agent (the agent only runs on Windows)")
    _, log = admin.get("/api/admin/audit?action=agent_angemeldet")
    check("login logged", log["total"] >= (2 if AGENT_RUNS else 1), str(log["total"]))

    setup_instance(args)


def setup_instance(args):
    """Second, empty instance (port 8092): setup wizard on first start."""
    print("Round 7: setup wizard")
    base = "http://127.0.0.1:8092"
    fresh = Client(base, "setup")
    def session():
        try:
            return fresh.get("/api/session")[1]
        except Exception:
            return None
    info = wait_for(session, lambda s: isinstance(s, dict) and s.get("setup"), 40)
    check("empty instance offers the setup", info and info["setup"] and info["state"] == "none", str(info))
    _, details = fresh.get("/api/setup")
    check("address matches, HTTPS missing", details["open"] and details["address_ok"] and not details["https"], str(details))
    text = subprocess.run([ENGINE, "exec", "bt-test-setup", "cat", "/data/setup-code.txt"], capture_output=True, text=True, encoding="utf-8").stdout
    code = text.split("Setup code: ", 1)[1].split()[0] if "Setup code" in text else ""
    body = {"code": "AAAA-BBBB-CCCC-DDDD", "company": "Muster AG", "username": "erika.admin", "display_name": "Erika Muster", "email": "erika@example.com", "password": "ein langes Passwort 7"}
    check("wrong code rejected", fresh.post("/api/setup", body)[0] == 403)
    check("short password rejected", fresh.post("/api/setup", dict(body, code=code, password="kurz"))[0] == 422)
    check("password with user name rejected", fresh.post("/api/setup", dict(body, code=code, password="erika.admin-12345"))[0] == 422)
    for weak in ("Passwort2026!", "Sommer2026!!", "123456789012"):
        check(f"easily guessed password rejected ({weak})", fresh.post("/api/setup", dict(body, code=code, password=weak))[0] == 422)
    check("invalid email rejected", fresh.post("/api/setup", dict(body, code=code, email="keine"))[0] == 422)
    status, value = fresh.post("/api/setup", dict(body, code=code.lower()))
    check("setup with code", status == 200 and value["next"] == "done", str(value))
    fresh.csrf = value["csrf"]
    _, me = fresh.get("/api/me")
    check("logged in as first administrator", me["is_admin"] and me["username"] == "erika.admin" and any(a["name"] == "Muster AG" for a in me["areas"]), str(me)[:200])
    check("not a second time", Client(base, "x").post("/api/setup", dict(body, code=code))[0] == 404 and not Client(base, "x").get("/api/session")[1]["setup"])
    gone = subprocess.run([ENGINE, "exec", "bt-test-setup", "ls", "/data"], capture_output=True, text=True).stdout
    check("code file deleted", "setup-code.txt" not in gone and "initial-credentials.txt" not in gone, gone)
    status, result = fresh.post("/api/admin/settings/mail/test", {"values": {"host": "mailpit", "port": "1025", "security": "none", "from": "setup@example.com"}, "secrets": {}, "to": "erika@example.com"})
    check("mail server checked in the wizard", status == 200 and result["ok"], str(result))
    check("mail server saved", fresh.post("/api/admin/settings/mail", {"values": {"host": "mailpit", "port": "1025", "security": "none", "from": "setup@example.com"}, "secrets": {}})[0] == 204)
    _, progress = fresh.get("/api/admin/setup")
    steps = {s["key"]: s for s in progress["steps"]}
    check("progress without sample data", steps["company"]["done"] and steps["mail"]["done"] and "demo" not in steps, str({k: v["done"] for k, v in steps.items()}))
    check("setup knows all steps, including agent and adoption",
          "agent" in steps and steps["persons"]["link"] == "verwaltung-uebernahme" and steps["catalog"]["link"] == "verwaltung-uebernahme", str(progress["steps"])[:400])
    _, report = fresh.post("/api/admin/selfcheck")
    found = {c["name"]: c for c in report["checks"]}
    check("no initial passwords, no credential files", found["Startpasswörter"]["state"] == "ok" and found["Zugangsdateien"]["state"] == "ok" and found["Beispieldaten"]["state"] == "ok", str(found["Startpasswörter"]))
    check("one administrator is a notice", found["Administratoren"]["state"] == "warn", str(found["Administratoren"]))
    check("no sample data to remove", not fresh.get("/api/admin/demo")[1]["present"])


def psql_setup_wizard(sql):
    """SQL as superuser against the database of instance 8092 (`setup_wizard`); returns (return code, output)."""
    run = subprocess.run([ENGINE, "exec", "bt-test-db", "psql", "-U", "postgres", "-d", "setup_wizard", "-At", "-v", "ON_ERROR_STOP=1", "-c", sql],
                         capture_output=True, text=True, encoding="utf-8", errors="replace")
    return run.returncode, run.stdout + run.stderr


def round7b(args, creds, admin, pid, cid):
    """Very last: adopt from the AD and remove sample data (changes almost everything)."""
    psql("UPDATE sessions SET reauth_at = now()")
    psql("UPDATE accounts SET is_admin = false WHERE username <> 'admin'")
    print("Round 7: four eyes for Microsoft and new administrators")
    ms = {"values": {"issuer": "http://bt-test-oidc:8080/entra", "client_id": "pakt-test", "trust_mfa": "0", "link_email": "0"}, "secrets": {}}
    check("with one administrator immediately", admin.post("/api/admin/settings/microsoft", ms)[0] == 204)
    check("Microsoft now from the app", {s["key"]: s for s in admin.get("/api/admin/settings")[1]["sections"]}["microsoft"]["values"]["link_email"] == "0")
    status, otp = admin.post("/api/admin/accounts", {"username": "zweite.admin", "display_name": "Zweite Administration", "is_admin": True})
    check("first further account becomes administrator immediately", status == 201 and otp["note"] == "", str(otp))
    status, otp3 = admin.post("/api/admin/accounts", {"username": "dritte.admin", "display_name": "Dritte Administration", "is_admin": True})
    third = next(a for a in admin.get("/api/admin")[1]["accounts"] if a["username"] == "dritte.admin")
    check("with two administrators the appointment waits", status == 201 and "bestätigt" in otp3["note"] and not third["is_admin"], str(otp3["note"]))
    second = Client(args.base, "zweite").login("zweite.admin", otp["password"])
    status, outcome = admin.call("DELETE", "/api/admin/settings/microsoft")[0:2]
    check("changing Microsoft waits for confirmation", status == 202, str(outcome))
    check("unchanged until then", {s["key"]: s for s in admin.get("/api/admin/settings")[1]["sections"]}["microsoft"]["source"] == "db")
    changes = second.get("/api/admin/changes")[1]["open"]
    sso_change = next(c for c in changes if c["kind"] == "sso")
    check("change visible without secrets", "geheim" not in json.dumps(changes), str(sso_change))
    check("second administrator confirms", second.post(f"/api/admin/changes/{sso_change['id']}/approve")[0] == 204)
    check("then environment variables again", {s["key"]: s for s in admin.get("/api/admin/settings")[1]["sections"]}["microsoft"]["source"] == "env")
    for change in second.get("/api/admin/changes")[1]["open"]:
        second.post(f"/api/admin/changes/{change['id']}/reject", {"note": "nur ein Test"})
    psql("UPDATE accounts SET is_admin = false, active = false WHERE username IN ('zweite.admin', 'dritte.admin')")

    print("Round 7: adopt structure from the AD")
    integrations = admin.get("/api/admin/integrations")[1]
    for c in integrations["connectors"]:
        admin.patch(f"/api/admin/connectors/{c['id']}", {"name": c["name"], "writes": c["writes"], "active": False})
    _, made = admin.post("/api/admin/connectors", {"name": "Agent Übernahme", "writes": False})
    agent = Client(args.base, "adopt")
    agent.headers = {"Authorization": f"Bearer {made['token']}", "User-Agent": "pakt-agent/1.2"}
    account = lambda i, login, name, ou, **extra: dict({"id": f"a-{i}", "login": login, "name": name, "mail": f"{login}@muster.example", "employee_id": f"M-{i}", "enabled": True, "ou": ou}, **extra)  # noqa: E731
    snapshot = {"host": "srv-muster", "systems": {"ad": {
        "accounts": [
            account(1, "fchef", "Frieda Chef", "Muster/Werk", department="Werk", title="Leitung"),
            account(2, "gwerk", "Gero Werk", "Muster/Werk/Montage", department="Montage", title="Monteur", manager="fchef"),
            account(3, "hoffice", "Hanna Office", "Muster/Verwaltung", title="Assistenz", manager="fchef"),
            account(4, "svc_druck", "Druckdienst", "Muster/Dienste", mail="", employee_id=""),
            account(5, "weg", "Wilma Weg", "Muster/Werk", enabled=False),
        ],
        "groups": [
            {"name": "DL_FS_Montage_M", "members": ["gwerk"], "groups": ["GG_Montage"]},
            {"name": "GG_Montage", "members": ["gwerk"], "description": "Montage, alle"},
            {"name": "GG_App_Kasse", "members": ["fchef", "hoffice"], "description": "Kassensystem"},
        ],
    }}}
    status, result = agent.post("/api/agent/snapshot", snapshot)
    check("snapshot with OUs", status == 200, str(result))
    status, page = admin.get("/api/admin/adopt")
    ous = {o["path"]: o for o in page["ous"]}
    check("OUs with intermediate levels", status == 200 and set(ous) == {"Muster", "Muster/Werk", "Muster/Werk/Montage", "Muster/Verwaltung", "Muster/Dienste"} and ous["Muster/Werk"]["accounts"] == 1 and ous["Muster"]["accounts"] == 0, str(list(ous)))
    people = {a["login"]: a for a in page["accounts"]}
    check("free active accounts, service account recognised", set(people) >= {"fchef", "gwerk", "hoffice", "svc_druck"} and "weg" not in people and people["svc_druck"]["service"] and not people["gwerk"]["service"], str(people.keys()))
    groups = {g["name"]: g for g in page["groups"]}
    check("suggestions from the group names", groups["DL_FS_Montage_M"]["title"] == "Ordner Montage, ändern" and groups["DL_FS_Montage_M"]["target_system"] == "files" and groups["GG_App_Kasse"]["title"] == "Kasse", str(groups.get("DL_FS_Montage_M")))
    check("already in the catalogue: not suggested", "GG_App_CRM" not in groups)
    root_area = next(a["id"] for a in page["areas"] if a["name"] == "Beispiel Holding")
    body = {
        "root_area": root_area,
        "areas": [{"ou": "Muster/Werk/Montage", "name": "Montage", "kind": "unit"}, {"ou": "Muster/Werk", "name": "Werk", "kind": "subsidiary"}, {"ou": "Muster/Verwaltung", "name": "Verwaltung", "kind": "unit"}],
        "persons": [{"system": "ad", "login": l} for l in ("fchef", "gwerk", "hoffice")],
        "groups": [{"system": "ad", "name": n, "title": groups[n]["title"], "section": groups[n]["section"], "level": groups[n]["level"], "risk": "medium", "target_system": groups[n]["target_system"], "tech": n} for n in ("DL_FS_Montage_M", "GG_App_Kasse")],
        "memberships": True, "apply": False,
    }
    status, preview = admin.post("/api/admin/adopt", body)
    check("check counts without changing", status == 200 and not preview["applied"] and (preview["areas"], preview["persons"], preview["catalog"], preview["grants"]) == (3, 3, 2, 3)
          and not any(p["name"] == "Gero Werk" for p in admin.get("/api/persons")[1]), str(preview))
    status, done = admin.post("/api/admin/adopt", dict(body, apply=True))
    check("adopted", status == 200 and done["applied"] and done["persons"] == 3, str(done))
    persons = {p["name"]: p for p in admin.get("/api/persons")[1]}
    gero = persons["Gero Werk"]
    check("person in the area of their OU, with manager", gero["area_name"] == "Montage" and gero["manager"] == "Frieda Chef" and gero["dept"] == "Montage" and gero["function"] == "Monteur", str(gero))
    areas = {a["name"]: a for a in admin.get("/api/admin")[1]["areas"]}
    check("areas nested", areas["Montage"]["parent"] == areas["Werk"]["id"] and areas["Werk"]["parent"] == root_area and areas["Werk"]["kind"] == "subsidiary", str(areas.get("Montage")))
    _, detail = admin.get(f"/api/persons/{gero['id']}")
    folder = next((g for g in detail["grants"] if g["name"].startswith("Ordner Montage")), None)
    check("membership as right, counts as fulfilled", folder and not folder["pending"] and not any("Montage" in t["title"] for t in detail["tasks"]), str(folder))
    check("account assigned", any(a["login"] == "gwerk" for a in detail["accounts"]), str(detail["accounts"]))
    drifts = [d for d in admin.get("/api/drifts")[1] if not d["resolved"]]
    check("no deviation for what was adopted", not any(d["who"] in ("Gero Werk", "Hanna Office") for d in drifts), str([(d["who"], d["object"]) for d in drifts])[:300])
    status, again = admin.post("/api/admin/adopt", dict(body, apply=True))
    check("second time creates nothing twice", status == 200 and (again["areas"], again["persons"], again["catalog"]) == (0, 0, 0) and len(again["notes"]) >= 5, str(again))
    check("adoption only for administrators", Client(args.base, "x").get("/api/admin/adopt")[0] == 401)

    print("Round 7: remove sample data")
    # A real person gets a right and the base role from the sample data: both must stay.
    admin.post(f"/api/persons/{gero['id']}/grants", {"catalog_id": cid["CRM, Benutzer"], "reason": "echt gebraucht"})
    _, info = admin.get("/api/admin/demo")
    counts = {c["label"]: c["count"] for c in info["counts"]}
    check("sample data counted", info["present"] and counts["Personen"] == 16 and counts["Konten"] == 9, str(counts))
    check("rejected without confirmation sentence", admin.post("/api/admin/demo", {"confirm": "ja"})[0] == 422)
    check("login as sample account possible beforehand", Client(args.base, "x").post("/api/login", {"username": "p.lang", "password": creds["p.lang"]})[0] == 200)
    status, result = admin.post("/api/admin/demo", {"confirm": "Beispieldaten entfernen"})
    removed = {l["label"]: l["count"] for l in result.get("removed", [])}
    check("removed", status == 200 and removed.get("Personen") == 16 and removed.get("Agenten") == 1, str(result)[:400])
    check("what real data needs stays", "Rechte im Katalog: CRM, Benutzer" in result["kept"] and "Bereiche: Beispiel Holding" in result["kept"], str(result["kept"]))
    persons = {p["name"] for p in admin.get("/api/persons")[1]}
    check("only real people left", persons >= {"Gero Werk", "Frieda Chef", "Hanna Office"} and "Anna Becker" not in persons and "Thomas Krämer" not in persons, str(persons))
    check("sample accounts can no longer log in", Client(args.base, "x").post("/api/login", {"username": "p.lang", "password": creds["p.lang"]})[0] == 401)
    check("dashboard, requests, reports and reconciliation keep running", all(admin.get(p)[0] == 200 for p in ("/api/dashboard", "/api/requests", "/api/reports", "/api/drifts", "/api/roles", "/api/tasks", "/api/admin", "/api/assets", "/api/reviews")))
    check("afterwards no sample data any more", not admin.get("/api/admin/demo")[1]["present"])
    check("tasks of the sample people are gone", not any(t["person_name"] == "Anna Becker" for t in admin.get("/api/tasks?all=true")[1]["tasks"]))
    _, log = admin.get("/api/admin/audit?action=beispieldaten_entfernt")
    check("removal logged, log stays", log["total"] == 1 and admin.get("/api/admin/audit")[1]["total"] > 200, str(log["total"]))
    gone = subprocess.run([ENGINE, "exec", args.container, "ls", "/data"], capture_output=True, text=True).stdout
    check("file with the credentials deleted", "initial-credentials.txt" not in gone, gone)


def iso_in(days):
    return (datetime.date.today() + datetime.timedelta(days=days)).isoformat()


def psql_value(sql):
    run = subprocess.run([ENGINE, "exec", "bt-test-db", "psql", "-U", "postgres", "-d", "pakt", "-At", "-c", sql], capture_output=True, text=True, encoding="utf-8", errors="replace")
    return run.stdout.strip()


def round6(args, creds, admin, pid):
    import os
    import tempfile
    root = pathlib.Path(__file__).resolve().parent.parent

    print("Round 6: notice of new versions")
    info = wait_for(lambda: admin.get("/api/admin/version")[1], lambda v: v.get("latest"), 30)
    check("installed version from the service", info["installed"] == V["installed"], str(info))
    check("what is new in the installed version from CHANGELOG.md", len(info["installed_notes"]) >= 5, str(info["installed_notes"][:2]))
    check("feed reports newer version", info["feed"] and info["latest"] == V["next"] and info["newer"], str(info))
    check("recognised as security update", info["security"], str(info))
    check("only changes after the installed one", [r["version"] for r in info["pending"]] == [V["next"], V["fix"]], str(info["pending"]))
    health = admin.get("/api/admin/health")[1]
    version_check = next((c for c in health["checks"] if c["name"] == "Version"), {})
    check("health check warns about the vulnerability", version_check.get("state") == "warn" and V["next"] in version_check.get("detail", ""), str(version_check))
    notes = wait_for(lambda: admin.get("/api/notifications")[1]["items"], lambda items: any("Sicherheitsupdate" in n["subject"] for n in items), 20)
    check("administrators notified (once)", sum(1 for n in notes if f"Pakt {V['next']}" in n["subject"]) == 1, str([n["subject"] for n in notes[:4]]))
    check("version page only for administrators", Client(args.base, "x").get("/api/admin/version")[0] == 401)

    print("Round 6: update with rollback")
    run = subprocess.run([ENGINE, "exec", args.container, "/src/target/release/server", "healthcheck", "--ready"], capture_output=True, text=True)
    check("readiness with version", run.returncode == 0 and run.stdout.strip() == V["installed"], run.stdout + run.stderr)
    run = subprocess.run([ENGINE, "exec", args.container, "/src/target/release/server", "migrate-only"], capture_output=True, text=True)
    check("migrations only (for the check on a copy)", run.returncode == 0 and "successfully" in run.stdout, run.stdout + run.stderr)
    psql("INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) VALUES (99990101, 'aus einer neueren Version', true, '\\x00', 0)")
    subprocess.run([ENGINE, "restart", args.container], check=True, capture_output=True)
    def health_status():
        try:
            return Client(args.base, "h").get("/health")[0]
        except Exception:
            return None
    healthy = wait_for(health_status, lambda s: s in (200, 503), 90)
    logs = subprocess.run([ENGINE, "logs", "--since", "2m", args.container], capture_output=True, text=True)
    check("older version starts with newer schema (rollback)", healthy in (200, 503) and "newer than this version" in (logs.stdout + logs.stderr), str(healthy))
    psql("DELETE FROM _sqlx_migrations WHERE version = 99990101")
    admin.login("admin", creds["admin"])

    print("Round 6: agent updates itself")
    script_bytes = (root / "tools" / "agent" / "pakt-agent.ps1").read_bytes()
    key = base64.b64decode((root / "tools" / "agent" / "update-key.txt").read_text().strip())
    signature = base64.b64decode((root / "tools" / "agent" / "pakt-agent.ps1.sig").read_text().strip())
    check("package in the repository validly signed", ecdsa_verify(key, script_bytes, signature))
    check("modified file fails", not ecdsa_verify(key, script_bytes + b" ", signature))
    page = admin.get("/api/admin/integrations")[1]
    agent_version = re.search(rb"\$Version = '([0-9.]+)'", script_bytes).group(1).decode()
    check(f"Pakt offers version {agent_version}, signed", page["agent_version"] == agent_version and page["agent_problem"] == "", str((page["agent_version"], page["agent_problem"])))
    demo = next(c for c in page["connectors"] if "Beispiel" in c["name"])
    status, rotated = admin.post(f"/api/admin/connectors/{demo['id']}/token")
    agent = Client(args.base, "agent")
    agent.headers = {"Authorization": f"Bearer {rotated['token']}", "User-Agent": "pakt-agent/1.0"}
    status, update = agent.get("/api/agent/update")
    check("agent asks for update", status == 200 and update["available"] and update["version"] == agent_version, str(update))
    check("checksum and signature match", update["sha256"] == hashlib.sha256(script_bytes).hexdigest() and ecdsa_verify(key, script_bytes, base64.b64decode(update["signature"])))
    status, raw_script, _ = agent.call("GET", "/api/agent/update/script")
    check("script exactly as signed", status == 200 and raw_script == script_bytes)
    check("no update without key", Client(args.base, "x").get("/api/agent/update")[0] == 401)
    page = admin.get("/api/admin/integrations")[1]
    check("outdated agent marked", next(c for c in page["connectors"] if c["id"] == demo["id"])["outdated"])
    health = admin.get("/api/admin/health")[1]
    check("health check names outdated agents", any(c["name"] == "Agenten" and "veraltet" in c["detail"] for c in health["checks"]))

    if AGENT_RUNS:
        work = tempfile.mkdtemp(prefix="pakt-update-")
        old_script = os.path.join(work, "pakt-agent.ps1")
        old_bytes = script_bytes.replace(b"$Version = '1.2'", b"$Version = '1.0'")
        pathlib.Path(old_script).write_bytes(old_bytes)
        sim = {"systems": {"ad": {"accounts": [{"id": "sim-1", "login": "ekaya", "name": "Elif Kaya", "mail": "e.kaya@example.com",
                                                 "employee_id": "", "enabled": True, "last_logon": ""}], "groups": []}}}
        sim_path = os.path.join(work, "simulation.json")
        pathlib.Path(sim_path).write_text(json.dumps(sim), encoding="utf-8")
        wrong_key = ec_mul(12345678901234567890)
        wrong = base64.b64encode(wrong_key[0].to_bytes(32, "big") + wrong_key[1].to_bytes(32, "big")).decode()
        cfg_path = os.path.join(work, "agent.json")
        pathlib.Path(cfg_path).write_text(json.dumps({"url": args.base, "token": rotated["token"], "updateKey": wrong}), encoding="utf-8")
        run = subprocess.run(powershell([old_script, "-Config", cfg_path, "-Simulation", sim_path, "-NurLesen"]),
                             capture_output=True, text=True, encoding="utf-8", errors="replace")
        check("foreign key: update rejected", "abgelehnt" in run.stdout and pathlib.Path(old_script).read_bytes() == old_bytes, run.stdout[-400:] + run.stderr[-400:])
        demo_now = next(c for c in admin.get("/api/admin/integrations")[1]["connectors"] if c["id"] == demo["id"])
        check("rejection visible in Pakt", "abgelehnt" in demo_now["last_error"], demo_now["last_error"])
        pathlib.Path(cfg_path).write_text(json.dumps({"url": args.base, "token": rotated["token"], "updateKey": base64.b64encode(key).decode()}), encoding="utf-8")
        run = subprocess.run(powershell([old_script, "-Config", cfg_path, "-Simulation", sim_path, "-NurLesen"]),
                             capture_output=True, text=True, encoding="utf-8", errors="replace")
        check("agent takes over the signed version", run.returncode == 0 and "aktualisiert" in run.stdout and pathlib.Path(old_script).read_bytes() == script_bytes,
              run.stdout[-400:] + run.stderr[-400:])
        check("previous version backed up as .bak", pathlib.Path(old_script + ".bak").read_bytes() == old_bytes)
        run = subprocess.run(powershell([old_script, "-Config", cfg_path, "-Simulation", sim_path, "-NurLesen"]),
                             capture_output=True, text=True, encoding="utf-8", errors="replace")
        demo_now = next(c for c in admin.get("/api/admin/integrations")[1]["connectors"] if c["id"] == demo["id"])
        check("next run with new version, no longer outdated", run.returncode == 0 and demo_now["version"] == "1.2" and not demo_now["outdated"], str(demo_now["version"]))
        _, audit = admin.get("/api/admin/audit?action=agent_aktualisierung")
        check("loading of the new version logged", any(e["action"] == "agent_aktualisierung" for e in audit["entries"]))
    else:
        print("  --   skipped: self-update of the agent (the agent only runs on Windows)")


def ec_add(p1, p2):
    if p1 is None:
        return p2
    if p2 is None:
        return p1
    (x1, y1), (x2, y2) = p1, p2
    if x1 == x2 and (y1 + y2) % P256_P == 0:
        return None
    if p1 == p2:
        slope = (3 * x1 * x1 - 3) * pow(2 * y1, P256_P - 2, P256_P) % P256_P
    else:
        slope = (y2 - y1) * pow(x2 - x1, P256_P - 2, P256_P) % P256_P
    x3 = (slope * slope - x1 - x2) % P256_P
    return x3, (slope * (x1 - x3) - y1) % P256_P


def ec_mul(k, point=P256_G):
    result = None
    while k:
        if k & 1:
            result = ec_add(result, point)
        point = ec_add(point, point)
        k >>= 1
    return result


def der_int(value):
    raw = value.to_bytes(32, "big").lstrip(b"\0") or b"\0"
    if raw[0] & 0x80:
        raw = b"\0" + raw
    return b"\x02" + bytes([len(raw)]) + raw


def ecdsa_sign(secret, message):
    import secrets
    e = int.from_bytes(hashlib.sha256(message).digest(), "big")
    while True:
        k = secrets.randbelow(P256_N - 1) + 1
        r = ec_mul(k)[0] % P256_N
        s = pow(k, P256_N - 2, P256_N) * (e + r * secret) % P256_N
        if r and s:
            body = der_int(r) + der_int(s)
            return b"\x30" + bytes([len(body)]) + body


def cbor(value):
    def head(major, n):
        if n < 24:
            return bytes([major << 5 | n])
        if n < 256:
            return bytes([major << 5 | 24, n])
        return bytes([major << 5 | 25]) + n.to_bytes(2, "big")
    if isinstance(value, int):
        return head(0, value) if value >= 0 else head(1, -1 - value)
    if isinstance(value, bytes):
        return head(2, len(value)) + value
    if isinstance(value, str):
        return head(3, len(value.encode())) + value.encode()
    if isinstance(value, dict):
        return head(5, len(value)) + b"".join(cbor(k) + cbor(v) for k, v in value.items())
    raise TypeError(value)


def b64u(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def unb64u(text):
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


class Authenticator:
    """Software passkey for the test: one key, one counter."""

    def __init__(self, rp_id, origin):
        import secrets
        self.rp_id, self.origin = rp_id, origin
        self.secret = secrets.randbelow(P256_N - 1) + 1
        self.public = ec_mul(self.secret)
        self.cred_id = secrets.token_bytes(20)
        self.count = 0
        self.user = b""

    def cose(self):
        x, y = self.public
        return cbor({1: 2, 3: -7, -1: 1, -2: x.to_bytes(32, "big"), -3: y.to_bytes(32, "big")})

    def client(self, kind, challenge, origin=None):
        return json.dumps({"type": kind, "challenge": challenge, "origin": origin or self.origin, "crossOrigin": False}).encode()

    def register(self, options, name):
        self.user = unb64u(options["user_id"])
        auth = hashlib.sha256(self.rp_id.encode()).digest() + bytes([0x45]) + (0).to_bytes(4, "big") + bytes(16) \
            + len(self.cred_id).to_bytes(2, "big") + self.cred_id + self.cose()
        attestation = cbor({"fmt": "none", "attStmt": {}, "authData": auth})
        return {"name": name, "challenge": options["challenge"], "id": b64u(self.cred_id),
                "client_data": b64u(self.client("webauthn.create", options["challenge"])), "attestation": b64u(attestation)}

    def assert_(self, options, verified=True, origin=None, count=None):
        self.count = self.count + 1 if count is None else count
        flags = 0x05 if verified else 0x01
        auth = hashlib.sha256(self.rp_id.encode()).digest() + bytes([flags]) + self.count.to_bytes(4, "big")
        client = self.client("webauthn.get", options["challenge"], origin)
        signature = ecdsa_sign(self.secret, auth + hashlib.sha256(client).digest())
        return {"challenge": options["challenge"], "id": b64u(self.cred_id), "client_data": b64u(client),
                "authenticator_data": b64u(auth), "signature": b64u(signature), "user_handle": b64u(self.user)}


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def raw(client, url):
    """GET without redirect; returns status, location and headers."""
    opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(client.jar), NoRedirect)
    try:
        with opener.open(url) as response:
            return response.status, response.headers.get("Location", ""), response.headers
    except urllib.error.HTTPError as err:
        return err.code, err.headers.get("Location", ""), err.headers


def wait_for(fetch, condition, seconds=40):
    value = None
    for _ in range(seconds):
        value = fetch()
        if condition(value):
            return value
        time.sleep(1)
    return value


def psql(sql):
    subprocess.run([ENGINE, "exec", "bt-test-db", "psql", "-U", "postgres", "-d", "pakt", "-q", "-c", sql],
                   check=True, capture_output=True)


def restart(args, client):
    subprocess.run([ENGINE, "restart", args.container], check=True, capture_output=True)
    for _ in range(40):
        time.sleep(1)
        try:
            if client.get("/api/session")[0] == 200:
                return
        except Exception:
            pass


def integrations(args, creds, login, admin, kraemer, kaya, auditor, graf, pid, cid):
    import os
    import tempfile

    groups = admin.get("/api/admin")[1]["groups"]
    gid = {g["name"]: g["id"] for g in groups}
    areas = {a["name"]: a["id"] for a in admin.get("/api/admin")[1]["areas"]}
    holding, vertrieb_gmbh = areas["Beispiel Holding"], areas["Beispiel Vertrieb GmbH"]

    print("Additional levels")
    ds = login("datenschutz")
    check("privacy sees no person pages", ds.get("/api/persons")[1] == [])
    status, privacy = ds.get("/api/privacy")
    check("privacy sees retention periods and people for the access request", status == 200 and len(privacy["persons"]) >= 10, str(status))
    status, body, headers = ds.call("GET", f"/api/persons/{pid['Anna Becker']}/disclosure")
    disclosure = json.loads(body.decode()) if status == 200 else {}
    check("access request under Art. 15 as JSON", status == 200 and disclosure["stammdaten"][0]["name"] == "Anna Becker"
          and disclosure["rechte"] and "auskunft" in disclosure and "attachment" in headers.get("content-disposition", ""), str(status))
    check("access request contains accounts from the reconciliation", any(k["konto"] == "abecker" for k in disclosure.get("konten_in_zielsystemen", [])))
    check("key user may not create an access request", kaya.call("GET", f"/api/persons/{pid['Anna Becker']}/disclosure")[0] == 403)
    check("manager may create an access request", kraemer.call("GET", f"/api/persons/{pid['Anna Becker']}/disclosure")[0] == 200)
    check("privacy: reports without people", ds.get("/api/reports")[1]["persons"] == 0)
    check("read log: auditor yes, key user no", auditor.get("/api/audit")[0] == 200 and kaya.get("/api/audit")[0] == 403)
    kaya_id = admin_account_id(admin, "e.kaya")
    before = kaya.get("/api/reports")[1]["persons"]
    kaya_people = len(kaya.get("/api/persons")[1])
    check("additional level 'reports only' granted",
          admin.post("/api/admin/duties", {"area_id": holding, "subject": {"type": "account", "id": kaya_id}, "duty": "reports"})[0] == 204)
    check("duplicate additional level rejected",
          admin.post("/api/admin/duties", {"area_id": holding, "subject": {"type": "account", "id": kaya_id}, "duty": "reports"})[0] == 409)
    after = kaya.get("/api/reports")[1]["persons"]
    check("reports now show all companies", after > before, f"{before} → {after}")
    check("person pages stay closed", kaya.get(f"/api/persons/{pid['Tim Roth']}")[0] == 404 and len(kaya.get("/api/persons")[1]) == kaya_people)
    _, pdf_body, pdf_headers = kaya.call("GET", "/api/reports/pruefbericht.pdf")
    check("audit report as PDF", pdf_body.startswith(b"%PDF-1.4") and b"Pr\xfcfbericht" in pdf_body and pdf_body.rstrip().endswith(b"%%EOF")
          and pdf_headers.get("content-type") == "application/pdf")
    check("audit report for an area", kraemer.call("GET", f"/api/reports/pruefbericht.pdf?area={vertrieb_gmbh}")[0] == 200)
    check("audit report for a foreign area refused", kraemer.call("GET", f"/api/reports/pruefbericht.pdf?area={areas['Buchhaltung']}")[0] == 404)
    duty = next(d for a in admin.get("/api/admin")[1]["areas"] for d in a["duties"] if d["subject"] == {"type": "account", "id": kaya_id})
    check("additional level revoked", admin.delete(f"/api/admin/duties/{duty['id']}")[0] == 204)
    check("afterwards only the own areas again", kaya.get("/api/reports")[1]["persons"] == before)

    # Recertify without "manage".
    review = next(r for r in kraemer.get("/api/reviews")[1] if not r["closed"])
    _, detail = kraemer.get(f"/api/reviews/{review['id']}")
    item = next((i for i in detail["items"] if i["keep"] is None and i["person_name"] != "Elif Kaya"), None)
    if item:
        check("without additional level key user may not decide", kaya.post(f"/api/reviews/{review['id']}/items/{item['id']}", {"keep": True})[0] == 403)
        admin.post("/api/admin/duties", {"area_id": vertrieb_gmbh, "subject": {"type": "account", "id": kaya_id}, "duty": "review"})
        check("with 'recertify only' key user decides", kaya.post(f"/api/reviews/{review['id']}/items/{item['id']}", {"keep": True})[0] == 204)
    else:
        check("open entry for recertification present", False)

    print("Sessions and appearance")
    second = login("admin")
    _, sessions = admin.get("/api/me/sessions")
    check("several sessions visible, one of them this one", len(sessions) >= 2 and sum(s["current"] for s in sessions) == 1, str(len(sessions)))
    check("device and login method recognised", all(s["device"] and s["method"] for s in sessions), str(sessions[:1]))
    check("logged out everywhere else", admin.delete("/api/me/sessions/others")[0] == 204)
    check("other session is ended", second.get("/api/me")[0] == 401)
    check("this session lives", admin.get("/api/me")[0] == 200)
    check("appearance saved on the account", admin.post("/api/me/theme", {"theme": "light"})[0] == 204 and admin.get("/api/me")[1]["theme"] == "light")
    check("unknown appearance rejected", admin.post("/api/me/theme", {"theme": "neon"})[0] == 422)

    print("Search and export the log")
    _, found = admin.get("/api/audit?q=Anna")
    check("search by text", found["total"] > 0 and all("anna" in (e["detail"] + e["actor"] + e["action"]).lower() for e in found["entries"]), str(found["total"]))
    _, logins = admin.get("/api/audit?action=anmeldung")
    check("filter by action", logins["total"] > 0 and {e["action"] for e in logins["entries"]} == {"anmeldung"})
    today = time.strftime("%Y-%m-%d")
    _, dated = admin.get(f"/api/audit?from={today}&to={today}")
    check("filter by period", dated["total"] > 0 and dated["chain_ok"])
    check("invalid date rejected", admin.get("/api/audit?from=gestern")[0] == 422)
    status, body, headers = admin.call("GET", "/api/audit.csv?action=anmeldung")
    text = body.decode("utf-8-sig")
    check("CSV with hash chain", status == 200 and text.startswith('"Nr";"Zeit"') and '"Hash"' in text.splitlines()[0]
          and headers.get("x-chain-ok") == "1", text[:80])
    _, page = admin.get("/api/audit?action=protokoll_exportiert")
    check("export is in the log", page["total"] >= 1)

    print("Fulfilment")
    fuchs = login("m.fuchs")
    check("fulfillers see no people", fuchs.get("/api/persons")[1] == [])
    _, mine = fuchs.get("/api/tasks")
    jonas_tasks = [t for t in mine["tasks"] if t["person_name"] == "Jonas Weber"]
    check("open tasks for the new colleague", mine["mine"] >= 3 and len(jonas_tasks) >= 3, str(mine["mine"]))
    _, jonas = admin.get(f"/api/persons/{pid['Jonas Weber']}")
    check("rights of the new person are not yet effective", all(g["pending"] for g in jonas["grants"]) and jonas["tasks"], str([g["pending"] for g in jonas["grants"]]))
    task = next(t for t in jonas_tasks if t["system"] == "ad" or t["system"] == "files")
    check("key user sees the task but may not complete it", kaya.post(f"/api/tasks/{task['id']}", {"done": True})[0] == 403)
    check("failure needs a note", fuchs.post(f"/api/tasks/{task['id']}", {"done": False, "note": ""})[0] == 422)
    check("reported as failed", fuchs.post(f"/api/tasks/{task['id']}", {"done": False, "note": "Gruppe gesperrt"})[0] == 204)
    check("triggered again", fuchs.post(f"/api/tasks/{task['id']}/retry")[0] == 204)
    check("fulfilment confirmed", fuchs.post(f"/api/tasks/{task['id']}", {"done": True, "note": "per RSAT"})[0] == 204)
    check("completing twice is not possible", fuchs.post(f"/api/tasks/{task['id']}", {"done": True})[0] == 409)
    _, jonas = admin.get(f"/api/persons/{pid['Jonas Weber']}")
    done_grant = next(g for g in jonas["grants"] if g["catalog_id"] == cid[task["title"]])
    check("afterwards the right is effective", not done_grant["pending"], str(done_grant))

    status, _ = kraemer.post(f"/api/persons/{pid['Elif Kaya']}/grants", {"catalog_id": cid["CRM, Benutzer"], "reason": "Außendienst"})
    _, tasks = admin.get("/api/tasks")
    crm = next((t for t in tasks["tasks"] if t["person_name"] == "Elif Kaya" and t["title"] == "CRM, Benutzer" and t["status"] == "open"), None)
    check("new right creates a task", status == 204 and crm and crm["change"] == "add" and crm["logins"] == ["ekaya"], str(crm))
    _, elif_ = admin.get(f"/api/persons/{pid['Elif Kaya']}")
    grant = next(g for g in elif_["grants"] if g["catalog_id"] == cid["CRM, Benutzer"])
    kraemer.post(f"/api/persons/{pid['Elif Kaya']}/grants/{grant['id']}/revoke", {"reason": "doch nicht"})
    _, tasks = admin.get("/api/tasks?all=true")
    crm_after = next(t for t in tasks["tasks"] if t["id"] == crm["id"])
    check("revocation before fulfilment cancels the task", crm_after["status"] == "cancelled", crm_after["status"])
    check("no revocation needed because never fulfilled",
          not any(t["person_name"] == "Elif Kaya" and t["title"] == "CRM, Benutzer" and t["status"] == "open" for t in tasks["tasks"]))
    lea = [t for t in tasks["tasks"] if t["person_name"] == "Lea Hoffmann"]
    check("exit: block accounts and remove rights", any(t["change"] == "disable" for t in lea) and any(t["change"] == "remove" for t in lea),
          str([(t["change"], t["title"]) for t in lea]))

    print("Ticket system")
    check("manual work goes via tickets", admin.patch("/api/admin/routes/manual", {"mode": "ticket", "group_id": None})[0] == 204)
    # A right by hand that Anna does not have yet and for which nothing is open.
    _, anna = admin.get(f"/api/persons/{pid['Anna Becker']}")
    held = {g["catalog_id"] for g in anna["grants"]}
    busy = {t["title"] for t in admin.get("/api/tasks")[1]["tasks"] if t["person_name"] == "Anna Becker"}
    _, catalog_now = admin.get("/api/catalog")
    erp = next(c for c in catalog_now if c["system"] == "manual" and c["active"] and c["risk"] != "high"
               and c["id"] not in held and c["title"] not in busy)
    status, _ = kraemer.post(f"/api/persons/{pid['Anna Becker']}/grants", {"catalog_id": erp["id"], "reason": "Katalogprojekt"})
    ticket = wait_for(lambda: next((t for t in admin.get("/api/tasks")[1]["tasks"]
                                    if t["person_name"] == "Anna Becker" and t["title"] == erp["title"]), None),
                      lambda t: t and t["status"] == "sent")
    check("ticket created", status == 204 and ticket and ticket["ticket_ref"].startswith("IAM-") and ticket["mode"] == "ticket", str(ticket))
    issues = json.loads(urllib.request.urlopen("http://127.0.0.1:8098/test/issues").read())
    issue = next((i for i in issues if ticket and i["key"] == ticket["ticket_ref"]), {})
    check("ticket describes person and right", "Anna Becker" in issue.get("summary", "") and "a.becker@example.com" in issue.get("description", ""), str(issue))
    if ticket and ticket["ticket_ref"]:
        urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:8098/test/close/{ticket['ticket_ref']}", data=b"", method="POST"))
        closed = wait_for(lambda: next(t for t in admin.get("/api/tasks?all=true")[1]["tasks"] if t["id"] == ticket["id"]),
                          lambda t: t["status"] == "done")
        check("closed ticket confirms the fulfilment", closed["status"] == "done" and closed["done_by"].startswith("Jira"), str(closed))
    _, anna = admin.get(f"/api/persons/{pid['Anna Becker']}")
    check("right is effective", not next(g for g in anna["grants"] if g["catalog_id"] == erp["id"])["pending"])
    admin.patch("/api/admin/routes/manual", {"mode": "task", "group_id": gid["ERP-Betreuung"]})

    print("Reconciliation from the snapshot")
    _, drifts = admin.get("/api/drifts")
    kinds = {(d["kind"], d["who"]) for d in drifts if not d["resolved"]}
    check("actual without target recognised", ("extra", "Tim Roth") in kinds and ("extra", "Ben Seidel") in kinds, str(kinds))
    check("target without actual recognised", ("missing", "Markus Schulz") in kinds)
    check("folder rights checked", {"acl_everyone", "acl_user", "acl_orphan", "acl_missing"} <= {k for k, _ in kinds})
    check("account without person recognised", ("extra", "Karin Schmidt") in kinds)
    ben = next(d for d in drifts if d["kind"] == "extra" and d["who"] == "Ben Seidel")
    check("removal ordered", kraemer.post(f"/api/drifts/{ben['id']}", {"action": "remove"})[0] == 204)
    _, tasks = admin.get("/api/tasks")
    check("task from the reconciliation", any(t["person_name"] == "Ben Seidel" and t["change"] == "remove" and t["from_drift"] for t in tasks["tasks"]))
    markus = next(d for d in drifts if d["kind"] == "missing" and d["who"] == "Markus Schulz")
    check("renewed fulfilment ordered", admin.post(f"/api/drifts/{markus['id']}", {"action": "redo"})[0] == 204)
    check("wrong action rejected", admin.post(f"/api/drifts/{next(d['id'] for d in drifts if d['kind'] == 'acl_user')}", {"action": "redo"})[0] == 422)
    tim = next(d for d in drifts if d["kind"] == "extra" and d["who"] == "Tim Roth")
    check("adopt into Pakt", graf.post(f"/api/drifts/{tim['id']}", {"action": "adopt"})[0] == 204)
    _, tim_detail = admin.get(f"/api/persons/{pid['Tim Roth']}")
    adopted = next((g for g in tim_detail["grants"] if g["catalog_id"] == cid["Ordner Finanzen, ändern"]), None)
    check("adopted right counts as effective immediately", adopted and not adopted["pending"] and adopted["source"] == "aus dem Abgleich übernommen", str(adopted))
    everyone = next(d for d in drifts if d["kind"] == "acl_everyone" and d["object"].endswith("Scans"))
    check("exception saved", admin.post(f"/api/drifts/{everyone['id']}", {"action": "exception"})[0] == 204)

    _, orphans = admin.get("/api/sync/orphans")
    check("exited person with active account", any(a["login"] == "lhoffmann" for a in orphans["still_enabled"]), str([a["login"] for a in orphans["still_enabled"]]))
    check("accounts without person listed", any(a["login"] == "kschmidt" for a in orphans["unmatched"]))
    check("service account deliberately without person", any(a["login"] == "svc_backup" for a in orphans["ignored"]))
    check("key user sees no accounts without person", kaya.get("/api/sync/orphans")[1]["unmatched"] == [])
    check("account assigned by hand", admin.post("/api/sync/links", {"system": "ad", "login": "kschmidt", "person_id": None, "note": "Testkonto"})[0] == 204)
    check("afterwards deliberately without person", any(a["login"] == "kschmidt" for a in admin.get("/api/sync/orphans")[1]["ignored"]))
    check("only administrators assign", kraemer.post("/api/sync/links", {"system": "ad", "login": "kschmidt", "person_id": None})[0] == 403)
    _, unused = admin.get("/api/sync/unused")
    check("unused rights: Markus for 130 days", any(r["person_name"] == "Markus Schulz" and r["days"] and r["days"] >= 120 for r in unused["rows"]),
          str([(r["person_name"], r["days"]) for r in unused["rows"]][:5]))
    check("unused by use of the group", any(r["person_name"] == "Tim Roth" and r["basis"] == "Nutzung der Gruppe" for r in unused["rows"]))
    _, resources = admin.get("/api/sync/resources")
    scans = next((f for f in resources["folders"] if f["path"].endswith("Scans")), None)
    check("folder rights with finding", scans and scans["findings"] == 1, str(scans))
    check("mailbox right without Pakt right", any(m["login"] == "e.kaya@example.com" and not m["covered"] for m in resources["mailboxes"]))
    check("folder rights not for key user", kaya.get("/api/sync/resources")[0] == 403)

    print("Agent")
    anon = Client(args.base, "agent")
    check("agent without key rejected", anon.post("/api/agent/snapshot", {"systems": {}})[0] == 401)
    anon.headers = {"Authorization": "Bearer rga_falsch"}
    check("agent with wrong key rejected", anon.get("/api/agent/tasks")[0] == 401)
    integrations = admin.get("/api/admin/integrations")[1]
    demo = next(c for c in integrations["connectors"] if "Beispiel" in c["name"])
    check("sample agent with four systems", sorted(demo["systems"]) == ["ad", "entra", "exchange", "files"], str(demo["systems"]))
    _, token = admin.post(f"/api/admin/connectors/{demo['id']}/token")
    check("new key", token["token"].startswith("rga_"))
    admin.patch(f"/api/admin/connectors/{demo['id']}", {"name": demo["name"], "writes": True, "active": True})
    check("the agent fulfils AD", admin.patch("/api/admin/routes/ad", {"mode": "agent", "group_id": gid["IT-Betrieb"]})[0] == 204)
    status, _ = kraemer.post(f"/api/persons/{pid['Elif Kaya']}/grants", {"catalog_id": cid["CRM, Benutzer"], "reason": "Außendienst, jetzt wirklich"})
    _, tasks = admin.get("/api/tasks")
    agent_task = next((t for t in tasks["tasks"] if t["person_name"] == "Elif Kaya" and t["title"] == "CRM, Benutzer" and t["status"] == "open"), None)
    check("task for the agent", status == 204 and agent_task and agent_task["mode"] == "agent", str(agent_task))
    check("agent tasks are only completed by administrators by hand", fuchs.post(f"/api/tasks/{agent_task['id']}", {"done": True})[0] == 403)

    if AGENT_RUNS:
        # Simulation: the test company's AD as a file; the agent carries out the task in it.
        work = tempfile.mkdtemp(prefix="pakt-agent-")
        days_ago = lambda d: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() - d * 86400))  # noqa: E731
        sim = {"systems": {"ad": {
            "accounts": [
                {"id": "sim-1", "login": "ekaya", "name": "Elif Kaya", "mail": "e.kaya@example.com", "employee_id": "", "enabled": True, "last_logon": days_ago(1)},
                {"id": "sim-2", "login": "abecker", "name": "Anna Becker", "mail": "a.becker@example.com", "employee_id": "P-1001", "enabled": True, "last_logon": days_ago(200)},
                {"id": "sim-3", "login": "testkonto", "name": "Test", "mail": "", "employee_id": "", "enabled": True, "last_logon": ""},
            ],
            "groups": [{"name": "GG_App_CRM", "members": ["abecker"]}],
        }}}
        sim_path = os.path.join(work, "simulation.json")
        cfg_path = os.path.join(work, "agent.json")
        with open(sim_path, "w", encoding="utf-8") as f:
            json.dump(sim, f)
        with open(cfg_path, "w", encoding="utf-8") as f:
            # Write only into groups matching a pattern (limits of the agent).
            json.dump({"url": args.base, "token": token["token"], "ad": {"groups": ["GG_*"]}}, f)
        script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "agent", "pakt-agent.ps1")
        run = subprocess.run(powershell([script, "-Config", cfg_path, "-Simulation", sim_path]),
                             capture_output=True, text=True, encoding="utf-8", errors="replace")
        output = run.stdout + run.stderr
        check("agent reports the snapshot", run.returncode == 0 and "Momentaufnahme gemeldet" in output, output[-600:])
        check("agent carries out the task", "umgesetzt" in output, output[-400:])
        with open(sim_path, encoding="utf-8-sig") as f:
            after = json.load(f)
        crm_group = next(g for g in after["systems"]["ad"]["groups"] if g["name"] == "GG_App_CRM")
        check("Elif is now in the group", "ekaya" in crm_group["members"], str(crm_group))
        _, tasks = admin.get("/api/tasks?all=true")
        done = next(t for t in tasks["tasks"] if t["id"] == agent_task["id"])
        check("task completed by the agent", done["status"] == "done" and done["done_by"].startswith("Agent"), str(done))
        _, elif_ = admin.get(f"/api/persons/{pid['Elif Kaya']}")
        check("right effective, account assigned via the email",
              not next(g for g in elif_["grants"] if g["catalog_id"] == cid["CRM, Benutzer"])["pending"]
              and any(a["login"] == "ekaya" and a["matched"] == "E-Mail" for a in elif_["accounts"]), str(elif_["accounts"]))
        run = subprocess.run(powershell([script, "-Config", cfg_path, "-Simulation", sim_path]),
                             capture_output=True, text=True, encoding="utf-8", errors="replace")
        check("second run: nothing left to do", "Keine Aufgaben" in run.stdout, run.stdout[-300:])
        _, drifts = admin.get("/api/drifts")
        open_keys = {(d["kind"], d["object"]) for d in drifts if not d["resolved"]}
        check("exception survives the new reconciliation", not any(k == "acl_everyone" and o.endswith("Scans") for k, o in open_keys), str(open_keys))
        check("no deviation for Elif any more", not any(d["who"] == "Elif Kaya" and d["object"] == "GG_App_CRM" and not d["resolved"] for d in drifts))
        _, unused = admin.get("/api/sync/unused")
        check("Anna has not logged in for 200 days", any(r["person_name"] == "Anna Becker" and r["days"] and r["days"] >= 199 for r in unused["rows"]))
        _, orphans = admin.get("/api/sync/orphans")
        check("new account without person", any(a["login"] == "testkonto" for a in orphans["unmatched"]))
    else:
        print("  --   skipped: agent run in the simulation (the agent only runs on Windows)")
    other = admin.post("/api/admin/connectors", {"name": "Zweiter Agent", "writes": False})[1]
    second_agent = Client(args.base, "agent2")
    second_agent.headers = {"Authorization": f"Bearer {other['token']}"}
    check("second agent for the same system rejected", second_agent.post("/api/agent/snapshot", {"systems": {"ad": {"accounts": []}}})[0] == 409)
    check("read-only agent gets no tasks", second_agent.get("/api/agent/tasks") == (200, []))
    check("read-only agent reports no results", second_agent.post(f"/api/agent/tasks/{agent_task['id']}", {"ok": True})[0] == 403)
    admin.patch("/api/admin/routes/ad", {"mode": "task", "group_id": gid["IT-Betrieb"]})

    print("Login with Microsoft")
    sso = Client(args.base, "sso")
    check("login page offers Microsoft", sso.get("/api/session")[1]["sso"])
    status, location, headers = raw(sso, args.base + "/api/sso/start")
    check("redirect to Entra with PKCE and nonce", status == 303 and "code_challenge_method=S256" in location and "nonce=" in location, location[:120])
    status, back, _ = raw(sso, location.replace("http://bt-test-oidc:8080", "http://127.0.0.1:8097"))
    check("callback with code", status in (302, 303) and "/api/sso/callback?code=" in back, back[:120])
    status, home, _ = raw(sso, back)
    check("callback logs in", status == 303 and home.endswith("/#uebersicht"), f"{status} {home}")
    _, info = sso.get("/api/session")
    sso.csrf = info.get("csrf", "")
    _, me = sso.get("/api/me")
    check("logged in as t.kraemer, MFA from Entra", info["state"] == "full" and me and me.get("username") == "t.kraemer" and me.get("sso_linked"), str(info))
    _, sessions = sso.get("/api/me/sessions")
    check("session shows Microsoft", any(s["current"] and s["method"].startswith("Microsoft") for s in sessions))
    forged = Client(args.base, "sso2")
    status, location, _ = raw(forged, args.base + "/api/sso/start")
    status, back, _ = raw(forged, location.replace("http://bt-test-oidc:8080", "http://127.0.0.1:8097"))
    stranger = Client(args.base, "fremd")
    status, home, _ = raw(stranger, back)
    _, info = stranger.get("/api/session")
    check("foreign browser cannot use the callback", status == 303 and info["state"] == "none" and info["sso_error"], str(info))
    kraemer_id = admin_account_id(admin, "t.kraemer")
    check("account only with Microsoft", admin.patch(f"/api/admin/accounts/{kraemer_id}", {"sso_only": True})[0] == 204)
    status, value = Client(args.base, "pw").post("/api/login", {"username": "t.kraemer", "password": creds["t.kraemer"]})
    check("password for Microsoft account rejected", status == 403 and value["code"] == "sso_only", str(value))
    check("password sessions ended, Microsoft session stays", kraemer.get("/api/me")[0] == 401 and sso.get("/api/me")[0] == 200)
    admin.patch(f"/api/admin/accounts/{kraemer_id}", {"sso_only": False})
    kraemer = sso

    print("Passkeys")
    key = Authenticator("localhost", "http://localhost:8091")
    status, options = admin.post("/api/passkeys/register/start")
    check("registration starts", status == 200 and options["rp_id"] == "localhost" and options["user_id"], str(options))
    status, result = admin.post("/api/passkeys/register/finish", key.register(options, "Testschlüssel"))
    check("passkey set up, recovery codes issued", status == 201 and len(result["codes"]) == 10, str(result))
    status, again = admin.post("/api/passkeys/register/start")
    replay = key.register(options, "noch einmal")
    check("challenge valid only once", admin.post("/api/passkeys/register/finish", replay)[0] == 422)
    check("passkey in the list", len(admin.get("/api/passkeys")[1]) == 1)
    nopw = Client(args.base, "passkey")
    status, options = nopw.post("/api/login/passkey/start")
    check("login without password starts", status == 200 and options["credentials"] == [])
    status, value = nopw.post("/api/login/passkey/finish", key.assert_(options, verified=False))
    check("rejected without verification on the device", status == 401, str(value))
    status, options = nopw.post("/api/login/passkey/start")
    status, value = nopw.post("/api/login/passkey/finish", key.assert_(options))
    check("logged in without password", status == 200 and value["next"] == "done", str(value))
    nopw.csrf = value["csrf"]
    check("session belongs to the administrator", nopw.get("/api/me")[1]["username"] == "admin")
    status, options = Client(args.base, "x").post("/api/login/passkey/start")
    check("old counter rejected", Client(args.base, "y").post("/api/login/passkey/finish", key.assert_(options, count=1))[0] == 401)
    status, options = Client(args.base, "x").post("/api/login/passkey/start")
    check("foreign origin rejected", Client(args.base, "y").post("/api/login/passkey/finish", key.assert_(options, origin="https://evil.example"))[0] == 401)
    mfa = Client(args.base, "mfa")
    status, value = mfa.post("/api/login", {"username": "admin", "password": creds["admin"]})
    check("with a passkey the password requires a second factor", status == 200 and value["next"] == "mfa_verify", str(value))
    mfa.csrf = value["csrf"]
    check("session names the passkey as the method", mfa.get("/api/session")[1]["mfa_passkey"])
    status, options = mfa.post("/api/login/passkey/start")
    check("second factor only with own key", options["credentials"] == [b64u(key.cred_id)], str(options))
    status, value = mfa.post("/api/login/passkey/finish", key.assert_(options, verified=False))
    check("second factor with passkey", status == 200, str(value))
    passkey_id = admin.get("/api/passkeys")[1][0]["id"]
    check("passkey removed", admin.delete(f"/api/passkeys/{passkey_id}")[0] == 204)

    print("Recurring recertification and retention periods")
    _, schedules = kraemer.get("/api/review-schedules")
    check("schedule from the sample data", any(s["reviewer"] == "manager" and s["every_months"] == 6 for s in schedules), str(schedules))
    status, created = kraemer.post("/api/review-schedules", {"area_id": vertrieb_gmbh, "title": "Jährlich Vertrieb", "every_months": 12,
                                                            "next_start": today, "days": 14, "reviewer": "owner"})
    check("schedule created", status == 201, str(created))
    check("invalid interval rejected", kraemer.post("/api/review-schedules", {"area_id": vertrieb_gmbh, "title": "Monatlich", "every_months": 1,
                                                                                 "next_start": today, "days": 14, "reviewer": "area"})[0] == 422)
    check("key user creates no schedules", kaya.post("/api/review-schedules", {"area_id": vertrieb_gmbh, "title": "Von mir", "every_months": 6,
                                                                                 "next_start": today, "days": 14, "reviewer": "area"})[0] == 403)
    check("period for people too short rejected", admin.post("/api/privacy/settings", {"retention_months": 2, "audit_retention_months": 120,
                                                                                      "notification_retention_months": 12, "unused_days": 90})[0] == 422)
    check("periods saved", admin.post("/api/privacy/settings", {"retention_months": 24, "audit_retention_months": 120,
                                                                     "notification_retention_months": 12, "unused_days": 90})[0] == 204)
    check("only administrators change periods", ds.post("/api/privacy/settings", {"retention_months": 24, "audit_retention_months": 120,
                                                                                 "notification_retention_months": 12, "unused_days": 90})[0] == 403)
    psql(f"UPDATE persons SET left_at = now() - interval '30 months' WHERE id = {pid['Lea Hoffmann']}")
    restart(args, admin)
    _, lea = admin.get(f"/api/persons/{pid['Lea Hoffmann']}")
    check("anonymised after the period", lea["person"]["name"] == f"Gelöschte Person {pid['Lea Hoffmann']}" and lea["person"]["email"] == "", str(lea["person"]["name"]))
    _, page = admin.get("/api/audit?action=person_anonymisiert")
    check("anonymisation without names in the log", page["total"] == 1 and "Lea" not in page["entries"][0]["detail"], str(page["entries"][:1]))
    check("log chain still intact", page["chain_ok"])
    _, reviews = kraemer.get("/api/reviews")
    started = next((r for r in reviews if r["title"].startswith("Jährlich Vertrieb")), None)
    check("schedule has started the recertification", started and started["reviewer"] == "owner" and started["schedule"] == "jährlich", str(started))
    _, detail = kraemer.get(f"/api/reviews/{started['id']}") if started else (0, {"items": []})
    check("owners entered as reviewers", any(i["reviewer_name"] for i in detail["items"]), str([i["reviewer_name"] for i in detail["items"]][:5]))
    _, schedules = kraemer.get("/api/review-schedules")
    yearly = next(s for s in schedules if s["title"] == "Jährlich Vertrieb")
    check("next start one year later", yearly["next_start"] > today, yearly["next_start"])


def usability(admin, login, pid, cid):
    """Extending fixed-term rights and My tasks only with own responsibility."""
    print("Operation: extending, My tasks")
    kraemer, lang, graf = login("t.kraemer"), login("p.lang"), login("c.graf")
    anna, item = pid["Anna Becker"], cid["Ordner Marketing, lesen"]
    _, work = kraemer.get("/api/my/work")
    entry = next((g for g in work["expiring"] if g["person_id"] == anna and g["title"] == "Ordner Marketing, lesen"), None)
    check("expiry under My tasks can be extended", entry is not None and entry["catalog_id"] == item and entry["valid_until_iso"], str(entry))
    if entry is None:
        return
    _, tasks = admin.get("/api/tasks?all=true")
    tasks_before = len([t for t in tasks["tasks"] if t["person_name"] == "Anna Becker"])
    body = {"person_id": anna, "catalog_id": item, "change": "grant", "reason": "Projekt läuft weiter"}
    check("extension without a later end rejected", kraemer.post("/api/requests", dict(body, valid_until=entry["valid_until_iso"]))[0] == 422)
    check("extension beyond the maximum duration rejected", kraemer.post("/api/requests", dict(body, valid_until=iso_in(400)))[0] == 422)
    status, request = kraemer.post("/api/requests", dict(body, valid_until=iso_in(60)))
    check("extension requested", status == 201 and request["reason"].startswith("Verlängerung (bisher bis "), str(request)[:300])
    check("second extension does not wait twice", kraemer.post("/api/requests", dict(body, valid_until=iso_in(70)))[0] == 409)
    _, detail = admin.get(f"/api/persons/{anna}")
    from_role = next((g for g in detail["grants"] if g.get("role_id")), None)
    check("right from a role not as an extension", from_role is not None
          and kraemer.post("/api/requests", {"person_id": anna, "catalog_id": from_role["catalog_id"], "change": "grant", "reason": "Projekt", "valid_until": iso_in(30)})[0] == 409)
    status, decided = lang.post(f"/api/requests/{request['id']}/decision", {"approve": True}) if status == 201 else (0, {})
    if status == 200 and decided.get("status") != "approved":
        status, decided = graf.post(f"/api/requests/{request['id']}/decision", {"approve": True})
    check("extension approved", status == 200 and decided.get("status") == "approved", str(decided)[:300])
    _, person = admin.get(f"/api/persons/{anna}")
    grant = next((g for g in person["grants"] if g["catalog_id"] == item and not g.get("role_id")), {})
    shown = datetime.date.fromisoformat(iso_in(60)).strftime("%d.%m.%Y")
    check("new end applies", grant.get("valid_until") in (iso_in(60), shown), str(grant.get("valid_until")))
    _, tasks = admin.get("/api/tasks?all=true")
    check("extension creates no fulfilment task", len([t for t in tasks["tasks"] if t["person_name"] == "Anna Becker"]) == tasks_before)
    _, mine = admin.get("/api/my/work")
    _, items = admin.get("/api/checklists")
    open_items = [i for i in items["items"] if not i["done"]]
    check("My tasks: only own checklist items", len(mine["checklist"]) < len(open_items)
          and all(not i["group_name"] or i["overdue"] for i in mine["checklist"]), f"{len(mine['checklist'])} von {len(open_items)}")


def my_team_access(login, pid):
    """My team: pure managers see only their team, the server refuses everything else."""
    print("My team: access")
    roth, lang = login("j.roth"), login("p.lang")
    _, me = roth.get("/api/me")
    check("j.roth is a pure manager with two employees", me.get("team_only") is True and me.get("team_size") == 2, str({k: me.get(k) for k in ("team_only", "team_size")}))
    for path in ["/api/persons", "/api/requests", "/api/overview", "/api/my/work", "/api/tasks", "/api/admin/settings", "/api/audit", "/api/catalog"]:
        status = roth.get(path)[0]
        check(f"pure manager: {path} refused", status == 403, str(status))
    check("pure manager: /api/teams no access", roth.get("/api/teams")[0] in (403, 404))
    check("pure manager: own account reachable", roth.get("/api/me")[0] == 200 and roth.get("/api/notifications")[0] == 200)
    _, me = lang.get("/api/me")
    check("manager with area is not a pure manager", me.get("team_only") is False and me.get("team_size", 0) >= 1, str({k: me.get(k) for k in ("team_only", "team_size")}))
    status, persons = lang.get("/api/persons")
    names = {p["name"] for p in persons} if status == 200 else set()
    check("manager with area sees people as before", "Anna Becker" in names and "Nina Vogel" not in names, str(status))


def my_team_read(login, pid):
    """My team: list and person, own employees only, without technical details."""
    print("My team: reading")
    roth = login("j.roth")
    status, team = roth.get("/api/team")
    names = {m["name"] for m in team.get("members", [])} if status == 200 else set()
    check("My team shows exactly the own employees", names == {"Markus Schulz", "Nina Vogel"}, f"{status} {names}")
    check("My team names the area", status == 200 and team.get("area_name") == "Einkauf", str(team.get("area_name") if status == 200 else team))
    status, nina = roth.get(f"/api/team/persons/{pid['Nina Vogel']}")
    check("person from the team readable", status == 200 and nina["member"]["name"] == "Nina Vogel", str(nina)[:200])
    check("rights without technical details", status == 200 and all("tech" not in g for g in nina["grants"]), str(nina.get("grants"))[:200])
    check("rights with type", status == 200 and nina["grants"] and all(g.get("kind") in ("license", "group", "mailbox", "folder", "app", "remote", "other") for g in nina["grants"]),
          str([g.get("kind") for g in nina.get("grants", [])]))
    check("without questions and devices: no equipment", status == 200 and nina.get("equipment") == [], str(nina.get("equipment")))
    check("foreign person not readable", roth.get(f"/api/team/persons/{pid['Anna Becker']}")[0] == 404)
    check("account without team: no My team", login("e.kaya").get("/api/team")[0] == 403)
    psql(f"UPDATE persons SET manager_id = {pid['Lars Brandt']} WHERE id = {pid['Nina Vogel']}")
    check("another manager entered: access gone immediately", roth.get(f"/api/team/persons/{pid['Nina Vogel']}")[0] == 404)
    psql(f"UPDATE persons SET manager_id = {pid['Jan Roth']} WHERE id = {pid['Nina Vogel']}")
    check("entered again: access is back", roth.get(f"/api/team/persons/{pid['Nina Vogel']}")[0] == 200)


def my_team_rights(login, admin, pid, cid):
    """My team: request and revoke rights; managers step preset, always a second person."""
    print("My team: rights")
    roth, nina, markus = login("j.roth"), pid["Nina Vogel"], pid["Markus Schulz"]
    trade_fair, erp = cid["Team Messe"], cid["ERP · Bestellungen freigeben"]
    psql("UPDATE catalog SET chain = '{manager,owner}' WHERE title = 'Team Messe'")
    status, made = roth.post(f"/api/team/persons/{nina}/requests", {"catalog_ids": [trade_fair], "missing": "", "reason": "Messe 2027"})
    check("manager requests a right", status == 201 and len(made) == 1, f"{status} {made}")
    if status == 201:
        rid = made[0]["id"]
        check("managers step preset", psql_value(f"SELECT name || ':' || array_to_string(steps, ',') FROM request_approvals WHERE request_id = {rid}") == "Jan Roth:manager")
        check("request waits for the owner", "Owner" in made[0]["waiting_for"] and psql_value(f"SELECT status FROM requests WHERE id = {rid}") == "open", made[0]["waiting_for"])
        check("manager does not decide themselves", roth.post(f"/api/requests/{rid}/decision", {"approve": True})[0] == 403)
    check("second request for the same right rejected", roth.post(f"/api/team/persons/{nina}/requests", {"catalog_ids": [trade_fair], "missing": "", "reason": "Messe 2027"})[0] == 409)
    status, made = roth.post(f"/api/team/persons/{nina}/requests", {"catalog_ids": [erp], "missing": "", "reason": "Vertretung Einkauf"})
    if status == 201:
        rid = made[0]["id"]
        check("high risk: no preset, second person in the chain",
              psql_value(f"SELECT COUNT(*) FROM request_approvals WHERE request_id = {rid}") == "0"
              and psql_value(f"SELECT 'second' = ANY (chain) FROM requests WHERE id = {rid}") == "t")
    else:
        check("high risk requested", False, f"{status} {made}")
    status, made = roth.post(f"/api/team/persons/{nina}/requests", {"catalog_ids": [cid["Ordner Marketing, lesen"]], "missing": "", "reason": "Kampagne"})
    check("right with maximum duration: requested with expiry up to the maximum duration", status == 201
          and psql_value(f"SELECT valid_until = current_date + 180 FROM requests WHERE id = {made[0]['id'] if status == 201 else 0}") == "t", f"{status} {made}")
    status, _ = roth.post(f"/api/team/persons/{nina}/requests", {"catalog_ids": [], "missing": "Adobe Creative Cloud", "reason": "Grafik"})
    _, items = admin.get(f"/api/persons/{nina}/checklist")
    check("missing right becomes an item for IT", status == 201 and any(i["title"] == "Neues Recht: Adobe Creative Cloud" for i in items), f"{status} {[i['title'] for i in items]}")
    _, view = roth.get(f"/api/team/persons/{nina}")
    templated = psql_value(f"SELECT COUNT(*) FROM checklist_items WHERE person_id = {nina} AND kind = 'join' AND template_id IS NOT NULL")
    check("missing right does not count towards the entry", str(view.get("onboarding_total")) == templated, f"{view.get('onboarding_total')} {templated}")
    check("rejected without right and without free text", roth.post(f"/api/team/persons/{nina}/requests", {"catalog_ids": [], "missing": "", "reason": "nichts"})[0] == 422)
    crm = cid["CRM, Benutzer"]
    psql(f"INSERT INTO person_grants (person_id, catalog_id, source, chain) VALUES ({nina}, {crm}, 'Test', '[]')")
    status, revoke = roth.post(f"/api/team/persons/{nina}/revoke", {"catalog_id": crm, "reason": "Projekt beendet"})
    check("no longer needed: revocation request", status == 201 and revoke.get("change") == "revoke", f"{status} {revoke}")
    status, _ = roth.post(f"/api/team/persons/{nina}/revoke", {"catalog_id": cid["Ordner Allgemein, lesen"], "reason": "brauche ich nicht"})
    check("right from a role cannot be revoked individually", status == 409, str(status))
    role = psql_value("SELECT id FROM roles WHERE name = 'Basisrolle'")
    check("role no longer fits: reported", roth.post(f"/api/team/persons/{nina}/role-hint", {"role_id": int(role), "reason": "arbeitet nur im Lager"})[0] == 204)
    _, notes = admin.get("/api/notifications")
    check("administration is informed", any(n["subject"].startswith("Rolle passt nicht mehr") for n in notes["items"]), str([n["subject"] for n in notes["items"][:5]]))
    check("foreign person: no request", roth.post(f"/api/team/persons/{pid['Anna Becker']}/requests", {"catalog_ids": [trade_fair], "missing": "", "reason": "Test"})[0] == 404)
    psql(f"UPDATE persons SET suspended_from = current_date WHERE id = {markus}")
    check("dormant person: no request", roth.post(f"/api/team/persons/{markus}/requests", {"catalog_ids": [trade_fair], "missing": "", "reason": "Test"})[0] == 409)
    psql(f"UPDATE persons SET suspended_from = NULL WHERE id = {markus}")
    psql("UPDATE catalog SET chain = '{}' WHERE title = 'Team Messe'")


def my_team_entry(args, login, admin, cid):
    """My team: report an entry with questions to the manager, rights and free text."""
    print("My team: entry")
    roth, fuchs = login("j.roth"), login("m.fuchs")
    status, form = roth.get("/api/team/form")
    questions = {q["title"]: q["template_id"] for q in form.get("questions", [])} if status == 200 else {}
    check("form: questions to the manager", set(questions) == {"Laptop nötig?", "Diensthandy nötig?", "Zutrittskarte nötig?"}, f"{status} {questions}")
    check("form: catalogue without technical details", status == 200 and form["catalog"] and all("tech" not in c for c in form["catalog"]))
    check("form: catalogue with type", status == 200 and all(c.get("kind") for c in form["catalog"]), str([c.get("kind") for c in form.get("catalog", [])][:5]))
    check("form: colleagues with their rights", status == 200 and any(c["name"] == "Markus Schulz" and c["catalog_ids"] for c in form["colleagues"]))
    if status != 200:
        return
    body = {"name": "Kim Test", "email": "k.test@example.com", "entry_date": iso_in(10), "function": "Einkauf operativ", "kind": "employee",
            "exit_date": "", "answers": [questions["Laptop nötig?"], questions["Zutrittskarte nötig?"]],
            "catalog_ids": [cid["Team Messe"], cid["Postfach angebote@, senden als"]], "missing": "Plotter-Zugang"}
    status, kim = roth.post("/api/team/persons", body)
    check("entry reported", status == 201 and kim.get("name") == "Kim Test", f"{status} {kim}")
    if status != 201:
        return
    _, detail = admin.get(f"/api/persons/{kim['id']}")
    person = detail.get("person", {})
    check("new person in the manager's area", person.get("area_name") == "Einkauf" and person.get("manager") == "Jan Roth", str({k: person.get(k) for k in ("area_name", "manager")}))
    _, items = admin.get(f"/api/persons/{kim['id']}/checklist")
    titles = {i["title"] for i in items}
    check("ticked questions become items, others do not",
          {"Laptop nötig?", "Zutrittskarte nötig?", "Neues Recht: Plotter-Zugang"} <= titles and "Diensthandy nötig?" not in titles, str(titles))
    check("rights as requests with reason entry",
          psql_value(f"SELECT COUNT(*) FROM requests WHERE person_id = {kim['id']} AND status = 'open' AND reason LIKE 'Eintritt Kim Test zum %'") == "2")
    status, view = roth.get(f"/api/team/persons/{kim['id']}")
    equipment = {e["title"]: e["state"] for e in view.get("equipment", [])} if status == 200 else {}
    check("equipment: ticked questions as requested", equipment == {"Laptop": "requested", "Zutrittskarte": "requested"}, str(equipment))
    laptop_item = next(i for i in items if i["title"] == "Laptop nötig?")
    admin.post(f"/api/checklists/{laptop_item['id']}", {"done": True, "note": "NB-0099"})
    purchasing = int(psql_value("SELECT id FROM areas WHERE name = 'Einkauf'"))
    admin.post("/api/assets", {"area_id": purchasing, "kind": "device", "label": "Diensthandy KT-1", "description": ""})
    phone = next(a["id"] for a in admin.get("/api/assets")[1]["assets"] if a["label"] == "Diensthandy KT-1")
    admin.post(f"/api/assets/{phone}/issue", {"person_id": kim["id"]})
    _, view = roth.get(f"/api/team/persons/{kim['id']}")
    equipment = {e["title"]: e["state"] for e in view.get("equipment", [])}
    check("equipment: completed and issued", equipment == {"Laptop": "ready", "Zutrittskarte": "requested", "Diensthandy KT-1": "issued"}, str(equipment))
    check("equipment: issued devices first, with date",
          view["equipment"][0]["title"] == "Diensthandy KT-1" and all(len(e["date"]) == 10 for e in view["equipment"]), str(view["equipment"]))
    _, notes = fuchs.get("/api/notifications")
    check("IT learns of the entry", any(n["subject"].startswith("Eintritt gemeldet") for n in notes["items"]), str([n["subject"] for n in notes["items"][:5]]))
    status, lia = roth.post("/api/team/persons", dict(body, name="Lia Ohne", email="", answers=[], catalog_ids=[], missing=""))
    check("entry possible without details", status == 201, f"{status} {lia}")
    restart(args, admin)
    _, items = admin.get(f"/api/persons/{lia['id']}/checklist") if status == 201 else (0, [])
    check("questions are not created by maintenance", not any(i["title"].endswith("nötig?") for i in items), str([i["title"] for i in items]))
    check("rejected without name", roth.post("/api/team/persons", dict(body, name=""))[0] == 422)
    check("external without end date rejected", roth.post("/api/team/persons", dict(body, name="Ext Test", kind="external", answers=[], catalog_ids=[], missing=""))[0] == 422)
    check("external: contract end before the entry rejected",
          roth.post("/api/team/persons", dict(body, name="Ext Früh", kind="external", exit_date=iso_in(5), answers=[], catalog_ids=[], missing=""))[0] == 422)
    status, ext = roth.post("/api/team/persons", dict(body, name="Ext Test", kind="external", exit_date=iso_in(60), answers=[], catalog_ids=[], missing=""))
    _, team = roth.get("/api/team")
    entry = next((m for m in team.get("members", []) if m["name"] == "Ext Test"), {})
    check("external staff appear as fixed-term, not as an exit", status == 201 and entry.get("phase") in ("active", "joining") and entry.get("kind") == "external"
          and entry.get("can_cancel") is False, str(entry))
    check("question from another type rejected", roth.post("/api/team/persons", dict(body, name="Falsch Test", answers=[999999], catalog_ids=[], missing=""))[0] == 422)
    status, _ = admin.post("/api/admin/checklist-templates", {"kind": "join", "title": "Parkplatz nötig?", "hint": "", "days": 0, "position": 9, "active": True, "ask_manager": True})
    _, templates = admin.get("/api/admin/checklist-templates")
    check("template as question to the manager", status == 201 and any(t["title"] == "Parkplatz nötig?" and t.get("ask_manager") is True for t in templates), str(status))


def my_team_exit(login, admin, pid):
    """My team: reporting an exit goes to IT immediately; withdrawing cleans up."""
    print("My team: exit")
    roth, fuchs, nina, markus = login("j.roth"), login("m.fuchs"), pid["Nina Vogel"], pid["Markus Schulz"]
    body = {"date": iso_in(20), "reason": "Eigene Kündigung", "urgent": False}
    check("exit in the past rejected", roth.post(f"/api/team/persons/{nina}/exit", dict(body, date=iso_in(-1)))[0] == 422)
    check("exit without reason rejected", roth.post(f"/api/team/persons/{nina}/exit", dict(body, reason=""))[0] == 422)
    _, team = roth.get("/api/team")
    kim = next((m for m in team.get("members", []) if m["name"] == "Kim Test"), None)
    if kim:
        check("exit before the entry rejected", roth.post(f"/api/team/persons/{kim['id']}/exit", dict(body, date=iso_in(5)))[0] == 422)
    status, value = roth.post(f"/api/team/persons/{nina}/exit", body)
    check("exit reported", status == 204, f"{status} {value}")
    _, detail = admin.get(f"/api/persons/{nina}")
    check("exit date set", detail.get("person", {}).get("exit_date") == iso_in(20), str(detail.get("person", {}).get("exit_date")))
    _, team = roth.get("/api/team")
    entry = next((m for m in team.get("members", []) if m["id"] == nina), {})
    check("My team shows the exit with progress", entry.get("phase") == "leaving" and entry.get("progress_total", 0) > 0, str(entry))
    _, notes = fuchs.get("/api/notifications")
    note = next((n for n in notes["items"] if n["subject"].startswith("Austritt gemeldet: Nina Vogel")), None)
    check("IT learns of the exit with a link to the file", note is not None and f"austritt{nina}" in note["link"], str(note))
    check("reason on the person", psql_value(f"SELECT exit_reason FROM persons WHERE id = {nina}") == "Eigene Kündigung")
    check("own exit can be withdrawn", entry.get("can_cancel") is True, str(entry))
    kim = psql_value("SELECT id FROM persons WHERE name = 'Kim Test'")
    psql(f"UPDATE persons SET exit_date = current_date + 40 WHERE id = {kim}")
    _, team = roth.get("/api/team")
    entry = next((m for m in team.get("members", []) if m["name"] == "Kim Test"), {})
    check("planned by HR: visible as exit, cannot be withdrawn", entry.get("phase") == "leaving" and entry.get("can_cancel") is False, str(entry))
    check("do not withdraw an exit planned by someone else", roth.post(f"/api/team/persons/{kim}/exit/cancel")[0] == 409)
    check("do not overwrite an exit planned by someone else", roth.post(f"/api/team/persons/{kim}/exit", dict(body, date=iso_in(50)))[0] == 409)
    psql(f"UPDATE persons SET exit_date = NULL WHERE id = {kim}")
    status, _ = roth.post(f"/api/team/persons/{markus}/exit", dict(body, urgent=True, reason="Fristlose Kündigung"))
    _, notes = fuchs.get("/api/notifications")
    check("immediate exit with priority", status == 204 and any(n["subject"].startswith("Fristloser Austritt: Markus Schulz") for n in notes["items"]), str(status))
    status, _ = roth.post(f"/api/team/persons/{markus}/exit/cancel")
    check("exit withdrawn", status == 204 and psql_value(f"SELECT exit_date IS NULL AND exit_reason = '' AND NOT exit_urgent FROM persons WHERE id = {markus}") == "t", str(status))
    _, notes = fuchs.get("/api/notifications")
    check("IT learns of the withdrawal", any(n["subject"].startswith("Austritt zurückgenommen: Markus Schulz") for n in notes["items"]))
    check("open exit items lapse", psql_value(f"SELECT COUNT(*) FROM checklist_items WHERE person_id = {markus} AND kind = 'leave' AND done_at IS NULL") == "0")
    check("foreign person: no exit", roth.post(f"/api/team/persons/{pid['Anna Becker']}/exit", body)[0] == 404)


def review_findings(args, login, admin, pid, cid):
    """Findings from the review: contract end of external staff, immediate, bulk request with existing items, file link, effective."""
    print("Review findings")
    roth, nina, markus = login("j.roth"), pid["Nina Vogel"], pid["Markus Schulz"]

    # HR extends an external person: no exit in My team.
    ext = int(psql_value("SELECT id FROM persons WHERE name = 'Ext Test'"))
    sponsor = psql_value(f"SELECT sponsor_id FROM persons WHERE id = {ext}")
    status, _ = admin.post(f"/api/persons/{ext}/exit", {"date": iso_in(90), "reason": "Vertrag verlängert"})
    _, team = roth.get("/api/team")
    entry = next((m for m in team.get("members", []) if m["id"] == ext), {})
    check("contract end extended: no exit in My team", status == 204 and entry.get("phase") != "leaving", f"{status} {entry}")

    # Manager without sponsor role: only an earlier end.
    psql(f"UPDATE persons SET sponsor_id = {pid['Anna Becker']} WHERE id = {ext}")
    body = {"date": iso_in(200), "reason": "läuft weiter", "urgent": False}
    check("manager does not extend external staff", roth.post(f"/api/team/persons/{ext}/exit", body)[0] == 409)
    check("contract end unchanged", psql_value(f"SELECT exit_date = current_date + 90 FROM persons WHERE id = {ext}") == "t")
    status, _ = roth.post(f"/api/team/persons/{ext}/exit", dict(body, date=iso_in(30), reason="Projekt endet früher"))
    check("she may report an earlier end", status == 204 and psql_value(f"SELECT exit_date = current_date + 30 FROM persons WHERE id = {ext}") == "t", str(status))
    psql(f"UPDATE persons SET sponsor_id = {sponsor}, exit_date = current_date + 60, exit_reason = '', exit_planned_by = NULL WHERE id = {ext}")
    psql("DELETE FROM notifications WHERE subject LIKE 'Austritt gemeldet: Ext Test%'")
    status, _ = roth.post(f"/api/team/persons/{ext}/exit", dict(body, date=iso_in(100)))
    check("as sponsor she may extend", status == 204, str(status))
    check("extension is not an exit", psql_value(f"SELECT exit_reason = '' AND NOT exit_urgent AND exit_date = current_date + 100 FROM persons WHERE id = {ext}") == "t"
          and psql_value("SELECT COUNT(*) FROM notifications WHERE subject LIKE 'Austritt gemeldet: Ext Test%'") == "0")
    psql(f"UPDATE persons SET exit_date = current_date + 60, exit_reason = '', exit_planned_by = NULL WHERE id = {ext}")

    # HR moves an immediate exit: immediate stays.
    status, _ = roth.post(f"/api/team/persons/{markus}/exit", {"date": iso_in(5), "reason": "Fristlose Kündigung", "urgent": True})
    admin.post(f"/api/persons/{markus}/exit", {"date": iso_in(6), "reason": "Fristlose Kündigung, verschoben"})
    check("immediate is kept when moving", status == 204 and psql_value(f"SELECT exit_urgent AND exit_date = current_date + 6 FROM persons WHERE id = {markus}") == "t")

    # Link to the file only for those allowed to open it.
    group = psql_value("INSERT INTO groups (name) VALUES ('Empfang Test') RETURNING id").splitlines()[0]
    status, otp = admin.post("/api/admin/accounts", {"username": "empfang.test", "display_name": "Empfang Test", "is_admin": False})
    account = psql_value("SELECT id FROM accounts WHERE username = 'empfang.test'")
    psql(f"INSERT INTO group_members (group_id, account_id) VALUES ({group}, {account})")
    item = psql_value(f"INSERT INTO checklist_items (person_id, kind, title, group_id, person_name, due_date) "
                      f"VALUES ({markus}, 'leave', 'Zutrittskarte einziehen', {group}, 'Markus Schulz', current_date + 6) RETURNING id").splitlines()[0]
    recipient = Client(args.base, "empfang")
    _, value = recipient.post("/api/login", {"username": "empfang.test", "password": otp["password"]})
    recipient.csrf = (value or {}).get("csrf", "")
    password = "Empfang-Test-2026!x"
    recipient.post("/api/me/password", {"current": otp["password"], "new": password})
    recipient = Client(args.base, "empfang2").login("empfang.test", password)
    _, page = recipient.get("/api/checklists")
    mine = next((i for i in page.get("items", []) if str(i["id"]) == item), {})
    check("checklist group without insight: item visible, without person and without file link",
          mine.get("title") == "Zutrittskarte einziehen" and mine.get("person_id") is None and mine.get("leave_person") is None, str(mine))
    _, page = admin.get("/api/checklists")
    mine = next((i for i in page.get("items", []) if str(i["id"]) == item), {})
    check("with insight: file link present", mine.get("leave_person") == markus, str(mine))
    psql(f"DELETE FROM checklist_items WHERE id = {item}")
    admin.post(f"/api/persons/{markus}/exit/cancel")

    # Bulk request with existing items: the existing one is skipped, the rest requested.
    held, open_, new = cid["Ordner Allgemein, lesen"], cid["Team Messe"], cid["Postfach angebote@, senden als"]
    status, made = roth.post(f"/api/team/persons/{nina}/requests", {"catalog_ids": [held, open_, new, new], "missing": "", "reason": "Wie bei Elif"})
    check("bulk request: existing and already requested skipped", status == 201 and [r["title"] for r in made] == ["Postfach angebote@, senden als"], f"{status} {made}")
    status, value = roth.post(f"/api/team/persons/{nina}/requests", {"catalog_ids": [held], "missing": "", "reason": "nochmal"})
    check("existing only: understandably rejected", status == 409 and "schon" in str(value), f"{status} {value}")

    # Effective only once fulfilled.
    rid, person, catalog = psql_value(
        "SELECT r.id || ',' || r.person_id || ',' || r.catalog_id FROM requests r WHERE r.status = 'approved' AND r.change = 'grant' AND r.catalog_id IS NOT NULL "
        "AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.person_id = r.person_id AND t.catalog_id = r.catalog_id AND t.status IN ('open', 'sent', 'failed')) "
        "ORDER BY r.id DESC LIMIT 1").split(",")
    task = psql_value(f"INSERT INTO tasks (person_id, catalog_id, change, person_name, title, system, mode) "
                      f"VALUES ({person}, {catalog}, 'add', 'Test', 'Test', 'manual', 'task') RETURNING id").splitlines()[0]
    view = next((r for r in admin.get("/api/requests")[1] if str(r["id"]) == rid), {})
    check("approved, task open: not effective yet", view.get("effective") is False, str({k: view.get(k) for k in ("id", "status", "effective")}))
    psql(f"UPDATE tasks SET status = 'done', done_at = now() WHERE id = {task}")
    view = next((r for r in admin.get("/api/requests")[1] if str(r["id"]) == rid), {})
    check("fulfilled: effective", view.get("effective") is True, str({k: view.get(k) for k in ("id", "status", "effective")}))


def rights_kind(admin):
    """Fixed type per catalogue entry: suggestion from system and title, changeable by hand, also for imports."""
    print("Type of rights")
    _, catalog = admin.get("/api/catalog")
    kinds = {c["title"]: c.get("kind") for c in catalog}
    expected = {"Lizenz Microsoft 365 E3": "license", "Team IT": "group", "Postfach angebote@, senden als": "mailbox",
                "Ordner Allgemein, lesen": "folder", "CRM, Benutzer": "app", "ERP · Lesezugriff": "app"}
    check("existing entries have a suggested type", all(kinds.get(t) == k for t, k in expected.items()),
          str({t: kinds.get(t) for t in expected}))
    entry = {"title": "VPN-Zugang Test", "section": "Zugänge", "system": "ad", "name": "VPN", "tech": "GG_VPN", "level": "Benutzer",
             "risk": "low", "description": "", "owner_id": None, "max_days": None, "active": True}
    status, _ = admin.post("/api/admin/catalog", entry)
    _, catalog = admin.get("/api/catalog")
    vpn = next((c for c in catalog if c["title"] == "VPN-Zugang Test"), {})
    check("new entry without type gets the suggestion", status == 201 and vpn.get("kind") == "remote", f"{status} {vpn.get('kind')}")
    if not vpn:
        return
    status, _ = admin.patch(f"/api/admin/catalog/{vpn['id']}", {**entry, "kind": "other"})
    check("type changed by hand", status in (200, 204) and psql_value(f"SELECT kind FROM catalog WHERE id = {vpn['id']}") == "other", str(status))
    admin.patch(f"/api/admin/catalog/{vpn['id']}", entry)
    check("changing without a type keeps the chosen type", psql_value(f"SELECT kind FROM catalog WHERE id = {vpn['id']}") == "other")
    check("unknown type rejected", admin.patch(f"/api/admin/catalog/{vpn['id']}", {**entry, "kind": "quatsch"})[0] == 422)
    psql("INSERT INTO catalog (title, section, system, name, tech, level, risk) VALUES ('Import Ordner Test', 'Ordner', 'files', 'x', 'x', 'lesen', 'low')")
    check("import without type gets a type", psql_value("SELECT kind FROM catalog WHERE title = 'Import Ordner Test'") == "folder")


def offboarding_file(args, login, admin, pid):
    """Exit file for IT: everything in one place, carry out now, message to the manager at the end."""
    print("Exit file")
    roth, fuchs, graf, nina = login("j.roth"), login("m.fuchs"), login("c.graf"), pid["Nina Vogel"]
    status, file_record = fuchs.get(f"/api/persons/{nina}/offboarding")
    check("fulfiller reads the file", status == 200 and file_record["name"] == "Nina Vogel" and file_record["manager"] == "Jan Roth", f"{status} {str(file_record)[:200]}")
    if status != 200:
        return
    titles = {i["title"] for i in file_record["checklist"]}
    check("file: IT's list", {"Postfach-Weiterleitung einrichten", "Laptop und Handy zurücknehmen"} <= titles, str(titles))
    check("file: rights as preview with date", len(file_record["preview"]) > 0 and all(p["revoke_on"] for p in file_record["preview"]), str(file_record["preview"])[:200])
    check("file: progress open, reason visible", file_record["done"] < file_record["total"] and file_record["exit_reason"] == "Eigene Kündigung" and file_record["can_execute"], str({k: file_record[k] for k in ("done", "total", "exit_reason", "can_execute")}))
    check("manager: no file", roth.get(f"/api/persons/{nina}/offboarding")[0] == 403)
    status, value = graf.get(f"/api/persons/{nina}/offboarding")
    check("without responsibility: no file", status == 404, f"{status} {str(value)[:80]}")
    check("there is no file without an exit", fuchs.get(f"/api/persons/{pid['Anna Becker']}/offboarding")[0] == 404)
    ext = int(psql_value("SELECT id FROM persons WHERE name = 'Ext Test'"))
    psql(f"UPDATE persons SET exit_date = current_date + 60 WHERE id = {ext}")
    check("external staff with distant contract end: no file", fuchs.get(f"/api/persons/{ext}/offboarding")[0] == 404)
    psql(f"UPDATE persons SET exit_date = current_date + 20 WHERE id = {ext}")
    check("external staff shortly before contract end: file", fuchs.get(f"/api/persons/{ext}/offboarding")[0] == 200)
    psql(f"UPDATE persons SET exit_date = current_date + 60 WHERE id = {ext}")
    it_ops = psql_value("SELECT id FROM groups WHERE name = 'IT-Betrieb'")
    fuchs_id = psql_value("SELECT id FROM accounts WHERE username = 'm.fuchs'")
    psql(f"DELETE FROM group_members WHERE group_id = {it_ops} AND account_id = {fuchs_id}")
    _, only_erp = fuchs.get(f"/api/persons/{nina}/offboarding")
    check("ERP support only: file yes, carry out now no", only_erp.get("can_execute") is False
          and fuchs.post(f"/api/persons/{nina}/offboarding/now")[0] == 403, str(only_erp.get("can_execute")))
    psql(f"INSERT INTO group_members (group_id, account_id) VALUES ({it_ops}, {fuchs_id})")
    status, value = fuchs.post(f"/api/persons/{nina}/offboarding/now")
    check("IT carries out the exit now", status == 204, f"{status} {value}")
    _, file_record = fuchs.get(f"/api/persons/{nina}/offboarding")
    check("afterwards: exited, revocations as tasks", file_record.get("left") is True and file_record.get("preview") == []
          and any(t["change"] == "disable" for t in file_record.get("tasks", [])) and any(t["change"] == "remove" for t in file_record.get("tasks", [])),
          str({k: file_record.get(k) for k in ("left", "preview")}) + str([t["change"] for t in file_record.get("tasks", [])]))
    check("carrying out twice is not possible", fuchs.post(f"/api/persons/{nina}/offboarding/now")[0] == 409)
    _, audit = admin.get("/api/audit")
    check("log: carried out immediately", any(e["action"] == "austritt_sofort_umgesetzt" for e in audit["entries"]))
    for item in file_record.get("checklist", []):
        if not item["done"]:
            admin.post(f"/api/checklists/{item['id']}", {"done": True, "note": "erledigt"})
    for task in file_record.get("tasks", []):
        if task["status"] not in ("done", "cancelled"):
            admin.post(f"/api/tasks/{task['id']}", {"done": True, "note": "erledigt"})
    _, file_record = fuchs.get(f"/api/persons/{nina}/offboarding")
    check("all completed", file_record.get("done") == file_record.get("total") and file_record.get("total", 0) > 0, str({k: file_record.get(k) for k in ("done", "total")}))
    restart(args, admin)
    restart(args, admin)
    _, notes = roth.get("/api/notifications")
    done_notes = [n for n in notes["items"] if "vollständig umgesetzt" in n["subject"]]
    check("manager learns of the completion exactly once", len(done_notes) == 1, str([n["subject"] for n in notes["items"][:5]]))
    others = psql_value(f"SELECT string_agg(id::text, ',') FROM persons WHERE manager_id = {pid['Jan Roth']} AND id <> {nina}")
    psql(f"UPDATE persons SET manager_id = {pid['Lars Brandt']} WHERE id IN ({others})")
    status, team = roth.get("/api/team")
    _, me = roth.get("/api/me")
    check("last team member exited: My team stays for 30 days", status == 200 and [m["name"] for m in team["members"]] == ["Nina Vogel"]
          and me.get("team_only") is True, f"{status} {me.get('team_only')}")
    psql(f"UPDATE persons SET manager_id = {pid['Jan Roth']} WHERE id IN ({others})")
    psql(f"UPDATE persons SET left_at = now() - interval '40 days' WHERE id = {nina}")
    check("file no longer visible to fulfillers after 30 days", fuchs.get(f"/api/persons/{nina}/offboarding")[0] == 404)


def standard_package(admin, login):
    """Standard package: adopt Microsoft licences, portals and equipment by ticking, never twice."""
    print("Standard package")
    status, pkg = admin.get("/api/admin/standard")
    groups = pkg.get("groups", []) if status == 200 else []
    items = {i["key"]: i for g in groups for i in g["items"]}
    keys = [g["key"] for g in groups] + [i["key"] for g in groups for i in g["items"]]
    check("standard package: list with 9 groups", status == 200 and len(groups) == 9, f"{status} {len(groups)}")
    check("standard package: keys unique", len(keys) == len(set(keys)))
    check("standard package: M365 E3 not present yet", items.get("m365-e3", {}).get("present") is False)
    check("standard package: sample questions and items recognised as existing",
          items.get("laptop", {}).get("present") is True and items.get("join-plan", {}).get("present") is True)
    templates = {g["key"]: g["templates"] for g in groups}
    check("standard package: groups with templates marked",
          templates.get("equipment") is True and templates.get("checklist") is True and templates.get("m365-business") is False, str(templates))
    for user in ("p.lang", "j.roth"):
        other = login(user)
        check(f"standard package: {user} no access", other.get("/api/admin/standard")[0] == 403
              and other.post("/api/admin/standard", {"keys": ["m365-e3"]})[0] == 403)
    it_ops = by_name(admin.get("/api/admin")[1]["groups"], "IT-Betrieb")["id"]
    items_before = psql_value("SELECT COUNT(*) FROM checklist_items")
    status, result = admin.post("/api/admin/standard", {"keys": ["m365-bp", "monitor", "vpn"], "device_group_id": it_ops})
    check("standard package: three entries adopted", status == 200 and result == {"created": 3, "skipped": 0}, f"{status} {result}")
    _, catalog = admin.get("/api/catalog")
    bp = [c for c in catalog if c["title"] == "Microsoft 365 Business Premium"]
    check("standard package: licence as a normal catalogue entry without target",
          len(bp) == 1 and bp[0]["kind"] == "license" and bp[0]["system"] == "entra" and bp[0]["tech"] == "SPB"
          and bp[0]["target"] == "" and bp[0]["active"], str(bp))
    vpn = by_name(catalog, "VPN", "title") or {}
    check("standard package: VPN as remote access with medium risk",
          vpn.get("kind") == "remote" and vpn.get("system") == "manual" and vpn.get("risk") == "medium", str(vpn))
    _, tpls = admin.get("/api/admin/checklist-templates")
    monitor = by_name(tpls, "Monitor nötig?", "title") or {}
    check("standard package: question to the manager with responsible group",
          monitor.get("ask_manager") is True and monitor.get("group_id") == it_ops and monitor.get("days") == -3, str(monitor))
    check("standard package: question creates no items for upcoming entries",
          psql_value("SELECT COUNT(*) FROM checklist_items") == items_before)
    status, form = login("j.roth").get("/api/team/form")
    check("standard package: question appears in the manager's entry form",
          status == 200 and "Monitor nötig?" in {q["title"] for q in form.get("questions", [])})
    status, result = admin.post("/api/admin/standard", {"keys": ["m365-bp", "monitor", "vpn"], "device_group_id": it_ops})
    _, catalog = admin.get("/api/catalog")
    check("standard package: adopting a second time creates nothing twice",
          status == 200 and result == {"created": 0, "skipped": 3}
          and sum(1 for c in catalog if c["title"] == "Microsoft 365 Business Premium") == 1, f"{status} {result}")
    own = {"title": "CRM", "section": "Eigenes", "system": "manual", "name": "CRM", "tech": "CRM_EIGEN", "level": "Benutzer",
           "risk": "low", "description": "unser eigenes CRM", "owner_id": None, "max_days": None, "active": True}
    admin.post("/api/admin/catalog", own)
    status, result = admin.post("/api/admin/standard", {"keys": ["crm"]})
    crm = by_name(admin.get("/api/catalog")[1], "CRM", "title") or {}
    check("standard package: own entry with the same title stays unchanged",
          status == 200 and result == {"created": 0, "skipped": 1} and crm.get("description") == "unser eigenes CRM", f"{status} {result}")
    status, result = admin.post("/api/admin/standard", {"keys": ["laptop"]})
    check("standard package: existing question skipped", status == 200 and result == {"created": 0, "skipped": 1}, f"{status} {result}")
    check("standard package: empty selection rejected", admin.post("/api/admin/standard", {"keys": []})[0] == 422)
    check("standard package: unknown entry rejected", admin.post("/api/admin/standard", {"keys": ["quatsch"]})[0] == 422)
    check("standard package: unknown group rejected",
          admin.post("/api/admin/standard", {"keys": ["desktop"], "device_group_id": 999999})[0] == 422)
    # Two admins (or two tabs) at the same time: each template exactly once, otherwise items would be created twice.
    race = ["desktop", "tablet", "car", "join-account", "leave-lock"]
    titles = "'desktop-pc nötig?', 'tablet nötig?', 'firmenwagen nötig?', 'konto und postfach anlegen', 'konto sperren'"
    admins = [login("admin") for _ in range(4)]
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        answers = list(pool.map(lambda c: c.post("/api/admin/standard", {"keys": race}), admins))
    created = sum(a[1]["created"] for a in answers if a[0] == 200)
    check("standard package: simultaneous adoption creates each template exactly once",
          all(a[0] == 200 for a in answers) and created == 5
          and psql_value(f"SELECT COUNT(*) FROM checklist_templates WHERE lower(title) IN ({titles})") == "5",
          f"{[a[0] for a in answers]} created={created}")
    _, drifts = admin.get("/api/drifts")
    check("standard package: adopted licence is not a deviation",
          not any("SPB" in d["object"] or "Business Premium" in d["object"] for d in drifts))
    _, log = admin.get("/api/admin/audit?action=katalog_angelegt")
    check("standard package: adoption logged", any("aus dem Standardpaket" in e["detail"] for e in log["entries"]))
    _, setup = admin.get("/api/admin/setup")
    step = by_name(setup["steps"], "standard", "key") or {}
    check("standard package: step in the setup, optional and done",
          step.get("optional") is True and step.get("done") is True, str(step))


def concurrent_limiter(args, admin):
    """Security review December 2026: many simultaneous guessing attempts do not get past the throttle
    (checking first and recording afterwards let through everyone who arrived before the first record)."""
    print("Throttle on simultaneous attempts")
    status, otp = admin.post("/api/admin/accounts", {"username": "rennen.test", "display_name": "Rennen Test", "is_admin": False})
    first = Client(args.base, "rennen")
    _, value = first.post("/api/login", {"username": "rennen.test", "password": otp["password"]})
    first.csrf = (value or {}).get("csrf", "")
    password = "Rennen-Test-2026!q"
    first.post("/api/me/password", {"current": otp["password"], "new": password})

    def wrong_password(_):
        return Client(args.base, "rennen-pw").post("/api/login", {"username": "rennen.test", "password": "falsch-falsch-falsch"})[0]

    with concurrent.futures.ThreadPoolExecutor(max_workers=20) as pool:
        codes = list(pool.map(wrong_password, range(20)))
    checked = sum(1 for c in codes if c != 429)
    check("password: at most 5 of 20 simultaneous attempts checked", checked <= 5, str(sorted(codes)))
    psql("DELETE FROM login_failures")

    user = Client(args.base, "rennen-mfa").login("rennen.test", password)
    status, setup = user.post("/api/mfa/setup/start")
    status, _ = user.post("/api/mfa/setup/finish", {"code": totp(setup["secret"])}) if status == 200 else (status, None)
    check("authenticator app set up", status == 200, str(status))
    second = Client(args.base, "rennen-code")
    _, value = second.post("/api/login", {"username": "rennen.test", "password": password})
    second.csrf = (value or {}).get("csrf", "")
    valid = {totp(setup["secret"], offset) for offset in (-1, 0, 1)} if status == 200 else set()
    guesses = [c for c in (f"{n:06d}" for n in range(100000, 100100)) if c not in valid][:20]

    def wrong_code(code):
        return second.post("/api/login/mfa", {"code": code})[0]

    with concurrent.futures.ThreadPoolExecutor(max_workers=20) as pool:
        codes = list(pool.map(wrong_code, guesses))
    checked = sum(1 for c in codes if c != 429)
    check("code: at most 5 of 20 simultaneous attempts checked", checked <= 5, str(sorted(codes)))
    status, _ = Client(args.base, "rennen-ok").post("/api/login", {"username": "rennen.test", "password": password})
    check("after rejected attempts no longer login lockout", status == 200, str(status))
    psql("DELETE FROM login_failures")


def hardening(args, admin):
    """Security review November 2026: login methods only freshly confirmed, four eyes when leaving a
    mandatory group, throttle on password change, agents only for own systems, link Microsoft deliberately."""
    print("Hardening (security review November 2026)")
    admin_id = admin_account_id(admin, "admin")
    stale = lambda: psql(f"UPDATE sessions SET reauth_at = now() - interval '2 hours' WHERE account_id = {admin_id}")  # noqa: E731
    fresh = lambda: psql(f"UPDATE sessions SET reauth_at = now() WHERE account_id = {admin_id}")  # noqa: E731
    reauth = lambda reply: reply[0] == 403 and isinstance(reply[1], dict) and reply[1].get("code") == "reauth_required"  # noqa: E731

    # With a stolen cookie do not set up an own login method or remove others.
    stale()
    check("new passkey only freshly confirmed", reauth(admin.post("/api/passkeys/register/start")))
    _, keys = admin.get("/api/passkeys")
    if keys:
        check("remove passkey only freshly confirmed", reauth(admin.delete(f"/api/passkeys/{keys[0]['id']}")))
    _, me = admin.get("/api/me")
    check("new email address only freshly confirmed", reauth(admin.post("/api/me/settings", {"email": "jemand@example.org", "notify_email": me["notify_email"]})))
    check("unchanged address without confirmation", admin.post("/api/me/settings", {"email": me["email"], "notify_email": me["notify_email"]})[0] == 204)
    _, group = admin.post("/api/admin/groups", {"name": "Härtung Passkey", "description": "Test", "mfa_required": True, "passkey_required": False})
    gid = group["id"] if isinstance(group, dict) and "id" in group else int(psql_value("SELECT id FROM groups WHERE name = 'Härtung Passkey'"))
    fresh()
    status, created = admin.post("/api/admin/accounts", {"username": "haertung", "display_name": "Härtung Test", "is_admin": False})
    check("test account created", status == 201, str(created))
    user_id = admin_account_id(admin, "haertung")
    stale()
    check("add member only freshly confirmed", reauth(admin.post(f"/api/admin/groups/{gid}/members", {"account_id": user_id})))
    fresh()
    check("member added", admin.post(f"/api/admin/groups/{gid}/members", {"account_id": user_id})[0] == 204)

    # Leaving a group with a 2FA requirement weakens the account: four eyes, and the group cannot simply be deleted.
    admins = int(psql_value("SELECT COUNT(*) FROM accounts WHERE is_admin AND active"))
    status, outcome = admin.delete(f"/api/admin/groups/{gid}/members/{user_id}")
    member = psql_value(f"SELECT COUNT(*) FROM group_members WHERE group_id = {gid} AND account_id = {user_id}") == "1"
    if admins > 1:
        check("removing a member from a mandatory group waits for a second administrator", status == 202 and member, f"{status} {outcome}")
        change = int(psql_value(f"SELECT id FROM admin_changes WHERE kind = 'member_remove' AND group_id = {gid} AND status = 'open'"))
        check("own request is not confirmed by oneself", admin.post(f"/api/admin/changes/{change}/approve")[0] == 403)
        check("group with requirement and members cannot be deleted", admin.delete(f"/api/admin/groups/{gid}")[0] == 409)
        admin.post(f"/api/admin/changes/{change}/reject", {"note": "Test zurückgezogen"})
    else:
        check("without a second administrator the removal applies immediately", status == 204 and not member, f"{status} {outcome}")

    # Password change throttled like login.
    user = Client(args.base, "haertung").login("haertung", created["password"])
    for _ in range(5):
        user.post("/api/me/password", {"current": "falsches Passwort 123", "new": "Weiche hinter Gleis sieben"})
    status, value = user.post("/api/me/password", {"current": "falsches Passwort 123", "new": "Weiche hinter Gleis sieben"})
    check("password change throttled after five failed attempts", status == 429, f"{status} {value}")

    # Agent reports no results for systems owned by another agent.
    owned = psql_value("SELECT system FROM snapshot_systems ORDER BY system LIMIT 1")
    task = psql_value("SELECT id || ',' || mode || ',' || status || ',' || system FROM tasks ORDER BY id LIMIT 1")
    if owned and task:
        task_id, mode, state, system = task.split(",")
        psql(f"UPDATE tasks SET mode = 'agent', status = 'sent', system = '{owned}' WHERE id = {task_id}")
        _, other = admin.post("/api/admin/connectors", {"name": "Agent fremdes System", "writes": True})
        stranger = Client(args.base, "agent3")
        stranger.headers = {"Authorization": f"Bearer {other['token']}"}
        status, _ = stranger.post(f"/api/agent/tasks/{task_id}", {"ok": True})
        unchanged = psql_value(f"SELECT status FROM tasks WHERE id = {task_id}") == "sent"
        check("agent reports no result for a foreign system", status == 404 and unchanged, f"{status}")
        psql(f"UPDATE tasks SET mode = '{mode}', status = '{state}', system = '{system}' WHERE id = {task_id}")
    else:
        print("  --   skipped: agent and foreign system (no tasks or systems)")

    # Link Microsoft deliberately instead of via the email address.
    if not admin.get("/api/session")[1].get("sso"):
        print("  --   skipped: Microsoft linking (login with Microsoft not set up)")
        return
    stale()
    check("linking with Microsoft only freshly confirmed", reauth(admin.post("/api/sso/link")))
    fresh()

    def follow_link():
        status, value = admin.post("/api/sso/link")
        if status != 200:
            return status, value, ""
        # With "prompt" the test server shows a login page instead of redirecting immediately (Entra: account selection).
        url = value["url"].replace("&prompt=select_account", "").replace("http://bt-test-oidc:8080", "http://127.0.0.1:8097")
        _, back, _ = raw(admin, url)
        status, home, _ = raw(admin, back)
        return status, value, home

    status, value, home = follow_link()
    check("linking starts at Microsoft with account selection", status == 303 and "prompt=select_account" in value.get("url", ""), str(value)[:120])
    _, info = admin.get("/api/session")
    check("already assigned Microsoft account not taken over", home.endswith("/#uebersicht") and "anderen Konto" in info.get("sso_error", ""), f"{home} {info.get('sso_error')}")
    kraemer_id = admin_account_id(admin, "t.kraemer")
    admin.patch(f"/api/admin/accounts/{kraemer_id}", {"sso_unlink": True})
    status, value, home = follow_link()
    _, me = admin.get("/api/me")
    check("Microsoft account deliberately linked", status == 303 and home.endswith("/#konto") and me.get("sso_linked"), f"{status} {home}")
    check("linking logged", "bewusst" in json.dumps(admin.get("/api/audit?action=sso_verknuepft")[1], ensure_ascii=False))


def review_dec3(args, admin):
    """Security review December 2026 (3): existing second factor before the passkey setup, passkey without
    password not for accounts with Microsoft only, administrator accounts not locked or taken over single-handedly."""
    print("Security review December 2026 (3)")
    admin_id = admin_account_id(admin, "admin")
    fresh = lambda: psql(f"UPDATE sessions SET reauth_at = now() WHERE account_id = {admin_id}")  # noqa: E731
    fresh()

    # Account with authenticator app whose group requires a passkey: first the code, then the setup.
    status, otp = admin.post("/api/admin/accounts", {"username": "app.passkey", "display_name": "App Passkey", "is_admin": False})
    check("test account created", status == 201, str(otp))
    first = Client(args.base, "app-passkey")
    _, value = first.post("/api/login", {"username": "app.passkey", "password": otp["password"]})
    first.csrf = (value or {}).get("csrf", "")
    password = "App-Passkey-2026!z"
    first.post("/api/me/password", {"current": otp["password"], "new": password})
    user = Client(args.base, "app-passkey2").login("app.passkey", password)
    _, setup = user.post("/api/mfa/setup/start")
    status, _ = user.post("/api/mfa/setup/finish", {"code": totp(setup["secret"])})
    check("authenticator app set up", status == 200, str(status))
    account = admin_account_id(admin, "app.passkey")
    group = psql_value("INSERT INTO groups (name, mfa_required, passkey_required) VALUES ('Prüfung nur Passkey', true, true) RETURNING id").splitlines()[0]
    psql(f"INSERT INTO group_members (group_id, account_id) VALUES ({group}, {account})")

    def password_login(name):
        client = Client(args.base, name)
        status, value = client.post("/api/login", {"username": "app.passkey", "password": password})
        client.csrf = (value or {}).get("csrf", "")
        return client, status, value

    probe, status, value = password_login("app-passkey3")
    check("password alone does not open the passkey setup", status == 200 and value["next"] == "mfa_verify", str(value))
    info = probe.get("/api/session")[1]
    check("session offers the code from the app", info["state"] == "mfa_verify" and info["mfa_totp"] and not info["passkey_only"], str(info))
    check("set up passkey only after the code", probe.post("/api/passkeys/register/start")[0] == 403)
    psql(f"UPDATE sessions SET stage = 'setup' WHERE account_id = {account} AND stage = 'mfa'")
    check("setup without confirmed factor rejected", probe.post("/api/passkeys/register/start")[0] == 403)

    second, status, value = password_login("app-passkey4")
    # A code is valid only once: if necessary wait for the next time step.
    for _ in range(3):
        status, value = second.post("/api/login/mfa", {"code": totp(setup["secret"])})
        if status == 200:
            break
        time.sleep(31 - time.time() % 30)
    check("after the code on to the passkey setup", status == 200 and value["next"] == "mfa_setup", f"{status} {value}")
    info = second.get("/api/session")[1]
    check("no full session yet", info["state"] == "mfa_setup" and info["passkey_only"] and second.get("/api/me")[0] == 403, str(info))
    key = Authenticator("localhost", "http://localhost:8091")
    status, options = second.post("/api/passkeys/register/start")
    check("passkey can be set up after confirmed code", status == 200, str(options))
    status, result = second.post("/api/passkeys/register/finish", key.register(options, "Nach dem Code"))
    info = second.get("/api/session")[1]
    second.csrf = info.get("csrf", "")
    check("fully logged in with new passkey", status == 201 and info["state"] == "full" and second.get("/api/me")[0] == 200, f"{status} {info}")

    # Passkey without password replaces the login: not for accounts with Microsoft only.
    psql(f"UPDATE accounts SET sso_only = true WHERE id = {account}")
    passwordless = Client(args.base, "app-passkey5")
    _, options = passwordless.post("/api/login/passkey/start")
    status, value = passwordless.post("/api/login/passkey/finish", key.assert_(options))
    check("passkey without password for an account with Microsoft only rejected", status == 403 and value["code"] == "sso_only", f"{status} {value}")
    psql(f"UPDATE accounts SET sso_only = false WHERE id = {account}")
    _, options = passwordless.post("/api/login/passkey/start")
    status, value = passwordless.post("/api/login/passkey/finish", key.assert_(options))
    check("otherwise passkey without password possible", status == 200 and value["next"] == "done", f"{status} {value}")
    psql(f"DELETE FROM group_members WHERE group_id = {group}; DELETE FROM groups WHERE id = {group}")

    # An administrator alone does not lock another administrator account and does not learn a password for it.
    fresh()
    made = {}
    for name in ("chef.eins", "chef.zwei"):
        status, made[name] = admin.post("/api/admin/accounts", {"username": name, "display_name": name.title(), "is_admin": False})
        check(f"account {name} created", status == 201, str(made[name]))
    psql("UPDATE accounts SET is_admin = true WHERE username IN ('chef.eins', 'chef.zwei')")
    eins = admin_account_id(admin, "chef.eins")
    status, value = admin.post(f"/api/admin/accounts/{eins}/password")
    check("no one-time password for administrator account", status == 409 and "password" not in value, f"{status} {value}")
    status, value = admin.post(f"/api/admin/accounts/{eins}/mfa-reset")
    check("resetting 2FA rejected as long as the initial password applies", status == 409, f"{status} {value}")
    psql(f"UPDATE accounts SET initial_password = false WHERE id = {eins}")
    check("resetting 2FA with the administrator's own password", admin.post(f"/api/admin/accounts/{eins}/mfa-reset")[0] == 204)
    psql(f"UPDATE sessions SET reauth_at = now() - interval '2 hours' WHERE account_id = {admin_id}")
    status, value = admin.patch(f"/api/admin/accounts/{eins}", {"active": False})
    check("locking an administrator only freshly confirmed", status == 403 and value["code"] == "reauth_required", f"{status} {value}")
    fresh()
    status, outcome = admin.patch(f"/api/admin/accounts/{eins}", {"active": False})
    still = psql_value(f"SELECT active AND is_admin FROM accounts WHERE id = {eins}") == "t"
    check("locking an administrator waits for confirmation", status == 202 and outcome["pending"] and still, f"{status} {outcome}")
    second = Client(args.base, "chef-zwei").login("chef.zwei", made["chef.zwei"]["password"])
    _, notes = second.get("/api/notifications")
    note = next((n for n in notes["items"] if "Bestätigung" in n["subject"]), {})
    stored = psql_value(f"SELECT link FROM notifications WHERE id = {int(note.get('id', 0))}")
    check("link of the notification with address",
          note.get("link") == "verwaltung-bestaetigungen" and stored == f"{args.base}/#verwaltung-bestaetigungen",
          f"{note} {stored}")
    change = next(c for c in second.get("/api/admin/changes")[1]["open"] if c["kind"] == "revoke_admin" and "sperren" in c["summary"])
    check("second administrator confirms the lock", second.post(f"/api/admin/changes/{change['id']}/approve")[0] == 204)
    check("locked and no administrator any more", psql_value(f"SELECT NOT active AND NOT is_admin FROM accounts WHERE id = {eins}") == "t")
    status, value = admin.post(f"/api/admin/accounts/{eins}/password")
    check("afterwards one-time password as for any account", status == 200 and value["password"], f"{status}")
    psql("UPDATE accounts SET is_admin = false, active = false WHERE username IN ('chef.eins', 'chef.zwei')")


if __name__ == "__main__":
    main()
