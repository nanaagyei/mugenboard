"""A pretend planning provider in the OpenAI format, for the UI tests: server.py PORT"""

import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# The third row blocks the first, which would close a circle: the preview has to leave it out.
SUGGESTIONS = [
    {
        "title": "Write the outline",
        "notes": "- [ ] Agree on the sections",
        "blocks": [2],
    },
    {"title": "Draft the text", "notes": "Start from the outline.", "blocks": [3]},
    {"title": "Ask for a review", "notes": "", "blocks": [1]},
]


class Provider(BaseHTTPRequestHandler):
    def answer(self, kind: str, body: str) -> None:
        data = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self) -> None:
        self.answer("application/json", json.dumps({"data": [{"id": "pretend"}]}))

    def do_POST(self) -> None:
        self.rfile.read(int(self.headers["Content-Length"]))
        part = json.dumps(
            {"choices": [{"delta": {"content": json.dumps(SUGGESTIONS)}}]}
        )
        used = json.dumps(
            {"choices": [], "usage": {"prompt_tokens": 1240, "completion_tokens": 310}}
        )
        self.answer(
            "text/event-stream", f"data: {part}\n\ndata: {used}\n\ndata: [DONE]\n\n"
        )


if __name__ == "__main__":
    ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Provider).serve_forever()
