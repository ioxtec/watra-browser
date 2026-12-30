"""Run a trusted local Watra package against a disposable loopback cookie test."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from threading import Event, Thread
from uuid import uuid4


def check_browser(app, home):
    ready = Event()
    route = "/" + uuid4().hex

    class Probe(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path == route:
                self.send_response(302)
                self.send_header("Set-Cookie", "probe=ok; HttpOnly; SameSite=Lax; Max-Age=60")
                self.send_header("Location", route + "/ready")
                self.end_headers()
            elif self.path == route + "/ready" and self.headers.get("Cookie") == "probe=ok":
                self.send_response(200)
                self.send_header("Content-Type", "text/plain")
                self.end_headers()
                self.wfile.write(b"Cookie check passed. Quit Watra to finish.")
                ready.set()
            else:
                self.send_error(404)

    # Keep Chromium's mock keychain strictly inside a disposable development profile.
    env = dict(os.environ, HOME=str(home), CFFIXED_USER_HOME=str(home))
    env.pop("WATRA_DEV_PROFILE_DIR", None)
    env.pop("WATRA_BACKGROUND_FIXTURE", None)
    with ThreadingHTTPServer(("127.0.0.1", 0), Probe) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}{route}"
        print(app, flush=True)
        process = subprocess.Popen([
            app / "Contents/MacOS/watra-desktop", "--watra-dev-profile",
            "--disable-background-networking", "--", url,
        ], env=env)
        try:
            if not ready.wait(30):
                raise RuntimeError("The test profile did not return the loopback cookie")
            print("Cookie check passed. Quit the test window with Cmd-Q.", flush=True)
            if process.wait(timeout=180) != 0:
                raise RuntimeError("Watra exited abnormally")
        finally:
            server.shutdown()
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    args = parser.parse_args()
    staging = Path(__file__).resolve().parents[1] / "target/apps.noindex"
    staging.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=staging) as directory:
        root = Path(directory)
        subprocess.run(["pkgutil", "--expand-full", args.package.resolve(), root / "expanded"], check=True)
        app = root / "expanded/app.pkg/Payload/Watra.app"
        subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
        home = root / "home"
        home.mkdir(mode=0o700)
        check_browser(app, home)


if __name__ == "__main__":
    main()
