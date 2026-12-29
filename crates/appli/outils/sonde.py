"""Sonde HTTP locale : note chaque requête reçue. usage : sonde.py <port> <journal>"""
import sys, http.server
port, journal = int(sys.argv[1]), sys.argv[2]
class H(http.server.BaseHTTPRequestHandler):
    def _note(self):
        with open(journal, "a") as f:
            f.write(f"{self.command} {self.path}\n")
        self.send_response(200); self.send_header("Content-Length", "0"); self.end_headers()
    do_GET = do_POST = do_HEAD = do_OPTIONS = _note
    def log_message(self, *a): pass
open(journal, "w").close()
http.server.HTTPServer(("127.0.0.1", port), H).serve_forever()
