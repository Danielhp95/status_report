"""A slow fake course site: /, /course/<c>/, /video/<c>/<n>.mp4 (deterministic bytes, throttled)."""
import http.server
import os
import sys
import time

COURSES = {"spin-basics": 6, "flow-arts-101": 8, "anti-spin-flowers": 5, "fire-safety": 3, "advanced-isolations": 7}
SIZE = 12 * 1024 * 1024
RATE = 0.4 * 1024 * 1024  # bytes/s per connection


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def page(self, body):
        data = f"<html><body>{body}</body></html>".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        p = self.path.strip("/").split("/")
        if p == [""]:
            return self.page("".join(f'<a href="/course/{c}/">{c}</a><br>' for c in COURSES))
        if len(p) == 2 and p[0] == "course" and p[1] in COURSES:
            return self.page("".join(f'<a href="/video/{p[1]}/{i:02d}-lesson.mp4">Lesson {i}</a><br>'
                                     for i in range(1, COURSES[p[1]] + 1)))
        if len(p) == 3 and p[0] == "video" and p[1] in COURSES:
            self.send_response(200)
            self.send_header("Content-Type", "video/mp4")
            self.send_header("Content-Length", str(SIZE))
            self.end_headers()
            chunk = bytes(range(256)) * 256  # 64 KiB
            sent = 0
            while sent < SIZE:
                self.wfile.write(chunk)
                sent += len(chunk)
                time.sleep(len(chunk) / RATE)
            return
        self.send_error(404)


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8765
    http.server.ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
