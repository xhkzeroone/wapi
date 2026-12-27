#!/usr/bin/env python3
"""A small JSON API for trying wapi with examples/shop-api. Listens on 127.0.0.1 only.

    python3 examples/demo-server.py          # dev on :8765, prod on :8766

Endpoints: POST /login (password "demo"), GET /ping, GET /users/<id>, PUT /users/<id>,
POST /orders (needs "Authorization: Bearer <token>"), DELETE /orders/<id>, GET /slow?s=10, ANY /echo.
"""
import json
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

TOKENS = {"dev": "dev-token-123", "prod": "prod-token-xyz"}
USERS = {
    42: {"id": 42, "name": "Lan", "email": "lan@example.test", "city": "Đà Nẵng", "active": True,
         "orders": [{"id": 7, "item": "Trà sen", "qty": 2, "total": 90000},
                    {"id": 8, "item": "Cà phê muối", "qty": 1, "total": 35000},
                    {"id": 9, "item": "Bánh mì", "qty": 3, "total": 60000}],
         "manager": None},
}


def make_handler(env):
    class H(BaseHTTPRequestHandler):
        server_version = "demo-api/1.0"

        def log_message(self, fmt, *args):
            sys.stderr.write(f"[{env}] {self.command} {self.path} -> {args[1] if len(args) > 1 else ''}\n")

        def send_json(self, code, obj, extra=None):
            body = json.dumps(obj, ensure_ascii=False).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("X-Env", env)
            for k, v in (extra or {}).items():
                self.send_header(k, v)
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(body)

        def read_body(self):
            n = int(self.headers.get("Content-Length") or 0)
            raw = self.rfile.read(n) if n else b""
            return raw

        def handle_any(self):
            u = urlparse(self.path)
            q = {k: v[0] for k, v in parse_qs(u.query).items()}
            parts = [p for p in u.path.split("/") if p]
            raw = self.read_body()
            body = None
            if raw:
                try:
                    body = json.loads(raw)
                except ValueError:
                    body = raw.decode("utf-8", "replace")
            auth = self.headers.get("Authorization", "")
            m = self.command
            if parts == ["login"] and m == "POST":
                if isinstance(body, dict) and body.get("password") == "demo":
                    return self.send_json(200, {"token": TOKENS[env], "user": body.get("user"), "expires_in": 3600})
                return self.send_json(401, {"error": "wrong user or password"})
            if parts == ["ping"]:
                return self.send_json(200, {"pong": True, "env": env, "time": int(time.time())})
            if parts == ["echo"]:
                return self.send_json(200, {"method": m, "path": u.path, "query": q,
                                            "headers": dict(self.headers), "body": body})
            if parts == ["slow"]:
                time.sleep(float(q.get("s", "10")))
                return self.send_json(200, {"slept": float(q.get("s", "10"))})
            if len(parts) == 2 and parts[0] == "users" and parts[1].isdigit():
                uid = int(parts[1])
                if uid not in USERS:
                    return self.send_json(404, {"error": "user not found", "id": uid})
                if m == "GET":
                    u2 = dict(USERS[uid])
                    if q.get("include") != "orders":
                        u2.pop("orders")
                    if q.get("lang") == "en":
                        u2["city"] = "Da Nang"
                    return self.send_json(200, u2)
                if m in ("PUT", "PATCH"):
                    if not isinstance(body, dict):
                        return self.send_json(400, {"error": "JSON object expected"})
                    USERS[uid].update({k: v for k, v in body.items() if k != "id"})
                    return self.send_json(200, USERS[uid])
            if parts == ["orders"] and m == "POST":
                if auth != f"Bearer {TOKENS[env]}":
                    return self.send_json(401, {"error": "missing or wrong bearer token"},
                                          {"WWW-Authenticate": "Bearer"})
                if not isinstance(body, dict) or "item" not in body:
                    return self.send_json(422, {"error": "body must be JSON with an 'item'"})
                order = {"id": 10, "status": "created", **body,
                         "content_type": self.headers.get("Content-Type"),
                         "trace": self.headers.get("X-Trace-Id")}
                return self.send_json(201, order, {"Location": "/orders/10"})
            if len(parts) == 2 and parts[0] == "orders" and m == "DELETE":
                self.send_response(204)
                self.send_header("X-Env", env)
                self.end_headers()
                return None
            return self.send_json(404, {"error": "no such endpoint", "method": m, "path": u.path})

        do_GET = do_POST = do_PUT = do_PATCH = do_DELETE = do_HEAD = do_OPTIONS = handle_any

    return H


def main():
    servers = []
    for env, port in (("dev", 8765), ("prod", 8766)):
        s = ThreadingHTTPServer(("127.0.0.1", port), make_handler(env))
        servers.append(s)
        threading.Thread(target=s.serve_forever, daemon=True).start()
        print(f"{env}: http://127.0.0.1:{port}", flush=True)
    try:
        threading.Event().wait()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
