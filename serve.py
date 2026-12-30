#!/usr/bin/env python3
"""Local dev server: serves web/, exposes media/ at /media/ and the license documents at /about/."""
import functools, http.server, pathlib, sys

ROOT = pathlib.Path(__file__).resolve().parent
DOCS = {"LICENSE.txt": "LICENSE", "NOTICE.txt": "NOTICE.md"}


class Handler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".wasm": "application/wasm"}

    def translate_path(self, path):
        p = pathlib.Path(super().translate_path(path))
        rel = p.relative_to(ROOT / "web")
        if rel.parts[:1] == ("media",):
            return str(ROOT / rel)
        if rel.parts[:1] == ("about",) and len(rel.parts) > 1:
            if rel.parts[1] == "licenses":
                return str(ROOT.joinpath(*rel.parts[1:]))
            if rel.parts[1] in DOCS:
                return str(ROOT / DOCS[rel.parts[1]])
        return str(p)

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()


class Server(http.server.ThreadingHTTPServer):
    # Browsers fetch many modules at once; the default backlog of 5 drops some.
    request_queue_size = 64


port = int(sys.argv[1]) if len(sys.argv) > 1 else 8068
handler = functools.partial(Handler, directory=str(ROOT / "web"))
print(f"http://localhost:{port}/")
Server(("127.0.0.1", port), handler).serve_forever()
