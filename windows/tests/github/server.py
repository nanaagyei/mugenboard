#!/usr/bin/env python3
"""A pretend GitHub on this computer, for the C# tests and the UI tests of the Windows app.

    python3 windows/tests/github/server.py PORT FOLDER

A debug build of the core talks to it with OPENBOARD_GITHUB=http://127.0.0.1:PORT. FOLDER is where a
test says how it should behave: `mode` holds one of

    ok        everything works (also without the file)
    pending   the code wasn't entered yet
    expired   the code ran out
    empty     signed in, but no repository was chosen
    lost      the repository can't be reached any more
    offline   it hangs up

and `pulls.json` the pull requests, as GitHub lists them.
"""

import datetime
import json
import pathlib
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, FOLDER = int(sys.argv[1]), pathlib.Path(sys.argv[2])
REPOSITORIES = [("ama/site", False), ("ama/clinic-app", True), ("ama/handbook", False)]
ISSUES = [
    ("Volunteer sign-up page drops the phone number", "bug"),
    ("Translate the donation page to French", "help wanted"),
    ("Add a dark mode", "enhancement"),
    ("Donation receipts should be sent within a day, with the donor's full name and the amount", "enhancement"),
    ("Update the privacy notice", "docs"),
    ("Map of clinics loads slowly on 3G", "bug"),
    ("Weekly report by email", None),
    ("Fix the broken link in the footer", "bug"),
]


def now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def labels(names):
    return [{"name": name, "color": "d73a4a"} for name in names]


def issue(number, title, body, names):
    return {"number": number, "title": title, "body": body, "labels": labels(names), "state": "open", "assignees": [],
            "html_url": f"https://github.com/ama/site/issues/{number}", "updated_at": now()}


issues = [issue(at + 1, title, "Details.", [name] if name else []) for at, (title, name) in enumerate(ISSUES)]
issues[1]["assignees"] = [{"login": "kofi"}]


def read(name, fallback):
    file = FOLDER / name
    return file.read_text(encoding="utf-8-sig").strip() if file.exists() else fallback


class GitHub(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def answer(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def handle_call(self):
        sent = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        path, _, query = self.path.partition("?")
        first_page = "page=1" in query.replace("per_page=1", "")
        mode = read("mode", "ok")
        if mode == "offline":
            self.connection.close()
        elif path == "/login/device/code":
            self.answer(200, {"device_code": "d", "user_code": "WDJB-MJHT", "interval": 1, "expires_in": 900,
                              "verification_uri": "https://github.com/login/device"})
        elif path == "/login/oauth/access_token":
            waiting = {"pending": "authorization_pending", "expired": "expired_token"}.get(mode)
            self.answer(200, {"error": waiting} if waiting else
                        {"access_token": "t", "token_type": "bearer", "expires_in": 28800, "refresh_token": "r"})
        elif path == "/user":
            self.answer(200, {"login": "ama"})
        elif path == "/user/installations":
            self.answer(200, {"installations": [] if mode == "empty" else [{"id": 1}]})
        elif path.endswith("/repositories"):
            self.answer(200, {"repositories": [{"full_name": name, "private": private} for name, private in REPOSITORIES]})
        elif path == "/repos/nanaagyei/mugenboard/releases/latest":
            page = "https://github.com/nanaagyei/mugenboard/releases/tag/v0.4.0"
            notes = "## What's new\n\n- **Saved views** keep a filter under a name\n- Reminders for due dates"
            self.answer(200, {"tag_name": "v0.4.0", "html_url": page, "body": notes})
        elif mode == "lost":
            self.answer(404, {"message": "Not Found"})
        elif path == "/repos/ama/site":
            self.answer(200, {"full_name": "ama/site", "private": False, "has_issues": True})
        elif path == "/repos/ama/handbook":
            self.answer(200, {"full_name": "ama/handbook", "private": False, "has_issues": True})
        elif path in ("/repos/ama/handbook/issues", "/repos/ama/handbook/pulls"):
            self.answer(200, [])
        elif path == "/repos/ama/site/issues" and self.command == "POST":
            made = json.loads(sent)
            issues.append(issue(len(issues) + 1, made["title"], made["body"], made["labels"]))
            self.answer(201, issues[-1])
        elif path == "/repos/ama/site/issues":
            found = [one for one in issues if "state=all" in query or one["state"] == "open"]
            self.answer(200, (found[::-1] if "direction=desc" in query else found) if first_page else [])
        elif path == "/repos/ama/site/pulls":
            self.answer(200, json.loads(read("pulls.json", "[]")) if first_page else [])
        elif path.endswith("/reviews"):
            self.answer(200, [])
        elif path.endswith("/assignees"):
            found, named = issues[int(path.split("/")[-2]) - 1], json.loads(sent)["assignees"]
            kept = [one for one in found["assignees"] if one["login"] not in named]
            found["assignees"] = kept + [{"login": name} for name in named] if self.command == "POST" else kept
            found["updated_at"] = now()
            self.answer(201 if self.command == "POST" else 200, found)
        elif path.startswith("/repos/ama/site/issues/"):
            found = issues[int(path.rsplit("/", 1)[1]) - 1]
            if self.command == "PATCH":
                for key, value in json.loads(sent).items():
                    found[key] = labels(value) if key == "labels" else value
                found["updated_at"] = now()
            self.answer(200, found)
        else:
            self.answer(404, {"message": "Not Found"})

    do_GET = do_POST = do_PATCH = do_DELETE = handle_call


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", PORT), GitHub).serve_forever()
