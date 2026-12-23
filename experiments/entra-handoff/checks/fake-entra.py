"""A stand-in for Entra's authorize and token endpoints, over plain HTTP on 127.0.0.1, so the
round trip can be checked without Microsoft. It plays the browser's part too: the authorize
endpoint answers with the redirect at once, as Entra does once a sign-in passes.

usage: python3 -I fake-entra.py <port> [refuse]
"""

import base64
import hashlib
import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlencode, urlparse

REFUSE = len(sys.argv) > 2 and sys.argv[2] == "refuse"
codes = {}  # code -> (code_challenge, redirect_uri)


def b64(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def jwt(claims):
    return ".".join([b64(b'{"alg":"none"}'), b64(json.dumps(claims).encode()), ""])


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        url = urlparse(self.path)
        q = {k: v[0] for k, v in parse_qs(url.query).items()}
        if not url.path.endswith("/oauth2/v2.0/authorize"):
            self.send_error(404)
            return
        if REFUSE:
            back = {
                "error": "access_denied",
                "error_description": "AADSTS53000: Device is not in required device state: compliant.",
                "state": q["state"],
            }
        else:
            assert q["code_challenge_method"] == "S256"
            code = b64(hashlib.sha256(q["state"].encode()).digest())
            codes[code] = (q["code_challenge"], q["redirect_uri"])
            back = {"code": code, "state": q["state"]}
        self.send_response(302)
        self.send_header("Location", q["redirect_uri"] + "/?" + urlencode(back))
        self.end_headers()

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])).decode()
        q = {k: v[0] for k, v in parse_qs(body).items()}
        challenge, redirect_uri = codes.pop(q.get("code"), (None, None))
        ok = (
            challenge is not None
            and q.get("grant_type") == "authorization_code"
            and q.get("redirect_uri") == redirect_uri
            and b64(hashlib.sha256(q["code_verifier"].encode()).digest()) == challenge
        )
        if ok:
            status, reply = 200, {
                "id_token": jwt({"tid": "fake-tenant", "preferred_username": "someone@example.com"}),
                "access_token": jwt({"aud": "00000003-0000-0000-c000-000000000000", "deviceid": "fake-device"}),
                "refresh_token": "opaque",
            }
        else:
            status, reply = 400, {"error": "invalid_grant", "error_description": "AADSTS54005: bad code or verifier"}
        data = json.dumps(reply).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


HTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
