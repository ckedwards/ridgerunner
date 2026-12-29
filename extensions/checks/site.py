"""A fake GitHub and identity provider for checks/e2e.sh, on 127.0.0.1:8443,
which Chromium reaches as github.com and login.example. Like GitHub's sign-in
for an organization: /private opens only with a token from a sign-in that
hasn't lapsed, and otherwise goes to /sso, a Continue page that clicks itself,
then a "Redirecting..." page of the site's own, then the identity provider,
whose form posts back to /saml/consume."""

import http.server
import ssl
import sys

N = 0
VALID = set()


class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, f, *a):
        sys.stderr.write("site: " + (f % a) + "\n")

    def send(self, code, body=b"", headers=()):
        self.send_response(code)
        for k, v in headers:
            self.send_header(k, v)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        host, path = self.headers.get("Host", "").split(":")[0], self.path
        cookie = self.headers.get("Cookie", "")
        if host == "login.example":
            return self.send(200, b"<form method=post action='https://github.com/saml/consume'>"
                             b"<input name=SAMLResponse value=x></form>"
                             b"<script>setTimeout(()=>document.forms[0].submit(),500)</script>")
        if host != "github.com":
            return self.send(404)
        if path.startswith("/private"):
            tokens = [c.strip()[13:] for c in cookie.split(";") if c.strip().startswith("user_session=")]
            if tokens and tokens[0] in VALID:
                return self.send(200, b"<h1>a private page</h1>")
            return self.send(302, headers=[("Location", "https://github.com/sso?return_to=/private")])
        if path.startswith("/lapse"):
            VALID.clear()
            return self.send(200, b"lapsed")
        if path.startswith("/redirecting"):
            return self.send(200, b"<p>Redirecting...</p><form action='https://login.example/authorize'></form>"
                             b"<script>setTimeout(()=>document.forms[0].submit(),800)</script>")
        if path.startswith("/sso"):
            return self.send(200, b"<h1>Single sign-on</h1><form action='https://github.com/redirecting'>"
                             b"<button>Continue</button></form>"
                             b"<script>setTimeout(()=>document.forms[0].submit(),1500)</script>")
        return self.send(200, b"<h1>github</h1>")

    def do_POST(self):
        global N
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.path != "/saml/consume":
            return self.send(404)
        N += 1
        token = "TOKEN-%d" % N
        VALID.add(token)
        self.send(302, headers=[
            ("Location", "https://github.com/"),
            ("Set-Cookie", "user_session=" + token + "; Path=/; Max-Age=1209600; Secure; HttpOnly; SameSite=Lax"),
            ("Set-Cookie", "__Host-user_session_same_site=" + token + "; Path=/; Max-Age=1209600; Secure; HttpOnly; SameSite=Strict"),
            ("Set-Cookie", "saved_user_sessions=2%3A" + token + "; Path=/; Max-Age=7776000; Secure; HttpOnly; SameSite=Lax"),
            ("Set-Cookie", "logged_in=yes; Domain=github.com; Path=/; Max-Age=31536000; Secure; HttpOnly; SameSite=Lax"),
        ])


server = http.server.ThreadingHTTPServer(("127.0.0.1", 8443), Site)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(sys.argv[1], sys.argv[2])
server.socket = context.wrap_socket(server.socket, server_side=True)
server.serve_forever()
