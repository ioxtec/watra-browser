#!/usr/bin/env python3
"""Exercise CEF storage recovery in disposable macOS development profiles."""

import argparse
from contextlib import closing, contextmanager
from http.cookies import SimpleCookie
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from mmap import ACCESS_READ, mmap
import os
import plistlib
from pathlib import Path
from queue import Empty, Queue
import signal
import socket
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Event, Thread
import time
from uuid import uuid4


FOREGROUND_EXIT = 86
COOKIE_NAMES = {"watra_persistent", "watra_session"}
SERVICE_WORKER = """
self.addEventListener("activate", event => event.waitUntil(self.clients.claim()));
self.addEventListener("fetch", event => {
    if (new URL(event.request.url).pathname === "/worker-marker") {
        event.respondWith(new Response("worker"));
    }
});
"""


def opfs_page(seed):
    return """<!doctype html><title>OPFS recovery</title><script type="module">
const seed = """ + json.dumps(seed) + """;
let report;
try {
    const root = await navigator.storage.getDirectory();
    const name = "marker.txt";
    async function read() {
        try {
            const file = await root.getFileHandle(name);
            return await (await file.getFile()).text();
        } catch (error) {
            if (error.name === "NotFoundError") return "missing";
            throw error;
        }
    }
    const before = await read();
    if (seed === "delete") {
        await root.removeEntry(name);
    } else if (seed !== null) {
        const file = await root.getFileHandle(name, {create: true});
        const live = seed.startsWith("live-");
        const writer = await file.createWritable(live ? {mode: "exclusive"} : {});
        await writer.write(seed);
        if (seed === "live-first") {
            // Confirm the engine enforces exclusivity before testing the other Space.
            try {
                const duplicate = await file.createWritable({mode: "exclusive"});
                await duplicate.abort();
                throw new Error("Exclusive lock was ignored");
            } catch (error) {
                if (error.name !== "NoModificationAllowedError") throw error;
            }
        }
        if (seed === "live-first" || seed.startsWith("live-survivor-")) {
            const response = await fetch("/hold-write");
            if (!response.ok) throw new Error("Write barrier timed out");
        }
        if (seed === "interrupt" || seed === "live-interrupt" || seed === "live-reload") {
            // Keep the uncommitted write alive until the document is discarded.
            window.pendingWriter = writer;
        } else {
            await writer.close();
        }
    }
    report = before + "|" + await read();
    if (window.pendingWriter) report += "|pending";
} catch (error) {
    report = "error|" + error.name;
}
await fetch("/report", {method: "POST", body: report});
if (seed === "live-reload" && window.pendingWriter) location.reload();
</script>"""


def indexed_db_page(seed):
    return """<!doctype html><title>IndexedDB recovery</title><script>
const seed = """ + json.dumps(seed) + """;
const report = (before, after) => fetch("/report", {
    method: "POST",
    body: (before ?? "") + "|" + (after ?? ""),
});
const reportError = event => report("error", event.target.error?.name);
const open = indexedDB.open("watra-recovery", 1);
open.onerror = reportError;
open.onupgradeneeded = () => open.result.createObjectStore("values");
open.onsuccess = () => {
    const database = open.result;
    const transaction = seed === null
        ? database.transaction("values")
        : database.transaction("values", "readwrite", {durability: "strict"});
    transaction.onabort = reportError;
    const store = transaction.objectStore("values");
    const before = store.get("marker");
    if (seed !== null) store.put(seed, "marker");
    const after = store.get("marker");
    transaction.oncomplete = () => {
        database.close();
        report(before.result, after.result);
    };
};
</script>"""


def service_worker_page(seed):
    return """<!doctype html><title>Service worker recovery</title><script type="module">
const seed = """ + json.dumps(seed) + """;
async function snapshot() {
    const cached = await caches.match("/cache-marker");
    const fetched = await fetch("/worker-marker");
    return (cached ? await cached.text() : "") + "/" + await fetched.text();
}
let report;
try {
    const before = await snapshot();
    if (seed !== null) {
        const cache = await caches.open("watra-recovery");
        await cache.put("/cache-marker", new Response(seed));
        const workers = navigator.serviceWorker;
        const controlled = workers.controller || new Promise(resolve =>
            workers.addEventListener("controllerchange", resolve, {once: true})
        );
        await workers.register("/worker.js");
        await controlled;
    }
    report = before + "|" + await snapshot();
} catch (error) {
    report = "error|" + error.name;
}
fetch("/report", {method: "POST", body: report});
</script>"""


def http_cache_page(_seed):
    return """<!doctype html><title>HTTP cache recovery</title><script>
fetch("/cached-marker", {cache: "force-cache"})
    .then(response => response.text())
    .catch(error => "error|" + error.name)
    .then(body => fetch("/report", {method: "POST", body}));
</script>"""


def expected_service_worker_report(before, after):
    previous = f"{before}/worker" if before else "/network"
    return f"{previous}|{after}/worker"


@contextmanager
def serve_fixture(*, storage="cookies"):
    storage_page = {
        "opfs": opfs_page,
        "account": account_page,
        "indexed-db": indexed_db_page,
        "service-worker": service_worker_page,
        "http-cache": http_cache_page,
    }.get(storage)
    state = {"seed": True if storage_page is None else None, "reports": Queue()}
    if storage == "opfs":
        state["release_writer"] = Event()
    if storage == "navigation":
        state.update(
            advance=Event(), advance_location=Event(), asset_requested=Event(), release_asset=Event(),
            advance_failure=Event(), failed_destination_requested=Event(), failed_destination_online=Event(),
        )
    if storage == "history-titles":
        state.update(reload=Event(), version=0)
    if storage == "split-view":
        state["positions"] = {}
    if storage == "tab-scroll":
        state.update(seed=None, redirect=False, layout_delay=0, report_before_layout=False)
    worker_resources = {}
    if storage == "service-worker":
        worker_resources = {
            "/worker.js": ("text/javascript", SERVICE_WORKER),
            "/worker-marker": ("text/plain", "network"),
        }

    class FixtureServer(ThreadingHTTPServer):
        def handle_error(self, request, client_address):
            # A forced stop can drop the HTTP connection while the fixture is replying.
            if not isinstance(sys.exc_info()[1], (BrokenPipeError, ConnectionResetError)):
                super().handle_error(request, client_address)

    class Fixture(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if storage == "opfs" and self.path == "/hold-write":
                state["reports"].put(b"writer-pending")
                self.send_response(204 if state["release_writer"].wait(20) else 408)
                self.end_headers()
                return
            if storage == "split-view" and self.path in ("/seed", "/left", "/right", "/other"):
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Cache-Control", "no-store")
                if self.path == "/seed":
                    self.send_header("Set-Cookie", "watra_persistent=split; Path=/; Max-Age=3600")
                self.end_headers()
                position = json.dumps(state["positions"].get(self.path))
                self.wfile.write(f"""<!doctype html><title>Split View fixture</title>
<style>body {{ margin: 0; width: 4000px; height: 6000px; }}</style>
<script>
setTimeout(() => {{
    const position = {position};
    if (position) scrollTo(...position);
    requestAnimationFrame(() => fetch("/report", {{
        method: "POST",
        body: JSON.stringify([location.pathname, scrollX, scrollY]),
    }}));
}}, 600);
</script>""".encode())
                return
            if storage == "tab-scroll" and self.path in ("/", "/redirected"):
                if self.path == "/" and state["redirect"]:
                    self.send_response(302)
                    self.send_header("Location", "/redirected")
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                position = json.dumps(state["seed"])
                delay = state["layout_delay"]
                width, height = (40, 40) if delay else (4000, 6000)
                layout = f"""
addEventListener('load', () => setTimeout(() => {{
    Object.assign(document.body.style, {{width: '4000px', height: '6000px'}});
    setTimeout(reportPosition, 250);
}}, {delay}));
""" if delay else "setTimeout(reportPosition, 600);"
                if state["report_before_layout"]:
                    layout += "setTimeout(reportPosition, 1350);"
                self.wfile.write(f"""<!doctype html><title>Tab scroll</title>
<style>body {{ margin: 0; width: {width}px; height: {height}px; }}</style>
<script>
function reportPosition() {{
    const position = {position};
    if (position) scrollTo(...position);
    requestAnimationFrame(() => fetch("/report", {{
        method: "POST",
        body: JSON.stringify([location.pathname, scrollX, scrollY]),
    }}));
}}
{layout}
</script>""".encode())
                return
            if storage == "navigation" and self.path in (
                "/", "/advance", "/advance-location", "/advance-failure", "/redirect", "/visited", "/slow", "/dropped",
            ):
                gate = {
                    "/advance": "advance",
                    "/advance-location": "advance_location",
                    "/advance-failure": "advance_failure",
                }.get(self.path)
                if gate:
                    self.send_response(204 if state[gate].wait(timeout=8) else 408)
                    self.end_headers()
                    return
                if self.path == "/dropped" and not state["failed_destination_online"].is_set():
                    self.connection.shutdown(socket.SHUT_RDWR)
                    self.close_connection = True
                    state["failed_destination_requested"].set()
                    return
                if self.path == "/slow":
                    state["asset_requested"].set()
                    self.send_response(204 if state["release_asset"].wait(timeout=8) else 408)
                    self.end_headers()
                    return
                if self.path == "/redirect":
                    self.send_response(302)
                    self.send_header("Location", "/visited")
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                if self.path == "/":
                    self.wfile.write(b'''<!doctype html><title>Navigation source</title><script>
fetch("/advance").then(response => { if (response.ok) location.href = "/redirect"; });
</script>''')
                elif self.path == "/dropped":
                    self.wfile.write(b'''<!doctype html><title>Destination online</title><script>
fetch("/report", {method: "POST", body: "destination-online"});
</script>''')
                else:
                    self.wfile.write(b'''<!doctype html><title>Navigation destination</title><img src="/slow"><script>
window.addEventListener("load", () => {
    document.title = "Visit ready";
    fetch("/report", {method:"POST", body:"visited" + location.hash});
    fetch("/advance-location").then(response => {
        if (response.ok) history.pushState(null, "", "/visited#tab-state");
    });
    fetch("/advance-failure").then(response => {
        if (response.ok) location.assign("/dropped");
    });
});
</script>''')
                return
            if storage == "history-titles" and self.path in ("/", "/reload", "/same"):
                if self.path == "/reload":
                    self.send_response(204 if state["reload"].wait(timeout=8) else 408)
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                if self.path == "/":
                    self.wfile.write(b'<title>Source</title><script>location.assign("/same");</script>')
                    return
                state["version"] += 1
                version = state["version"]
                reload = (
                    'fetch("/reload").then(response => { if (response.ok) location.reload(); });'
                    if version == 1 else ""
                )
                page = f"""<!doctype html><title>Page version {version}</title><script>
window.addEventListener("load", () => {{
    fetch("/report", {{method: "POST", body: "{version}"}});
    {reload}
}});
</script>"""
                self.wfile.write(page.encode())
                return
            if storage == "zoom" and self.path == "/":
                self.send_response(200)
                self.send_header("Content-Type", "text/html")
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                self.wfile.write(b"""<!doctype html><title>Page zoom</title><script>
let previous;
setInterval(() => {
    if (previous !== devicePixelRatio) {
        previous = devicePixelRatio;
        fetch("/report", {method:"POST", body:String(previous)});
    }
}, 100);
</script>""")
                return
            if storage == "popup" and self.path in ("/", "/popup"):
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Cache-Control", "no-store")
                if self.path == "/popup":
                    self.send_header("Set-Cookie", "watra_session=fixture; Path=/; HttpOnly")
                self.end_headers()
                script = (
                    'if (!window.open("/popup", "watra-fixture", "width=420,height=300")) '
                    'fetch("/report", {method:"POST", body:"blocked"});'
                    if self.path == "/" and state["seed"]
                    else 'fetch("/report", {method:"POST", body:"fixture"});'
                )
                self.wfile.write(f"<!doctype html><title>Popup recovery</title><script>{script}</script>".encode())
                return
            if storage == "http-cache" and self.path == "/cached-marker":
                body = (state["seed"] or "network").encode()
                self.send_response(200)
                self.send_header("Content-Type", "text/plain")
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Cache-Control", "public, max-age=3600")
                self.end_headers()
                self.wfile.write(body)
                return
            if self.path in worker_resources:
                content_type, body = worker_resources[self.path]
                self.send_response(200)
                self.send_header("Content-Type", content_type)
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                self.wfile.write(body.encode())
                return
            if self.path != "/":
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Cache-Control", "no-store")
            if storage_page is not None:
                if storage == "account" and state["seed"]:
                    self.send_header("Set-Cookie", f"account={state['seed']}; Path=/; HttpOnly; Max-Age=86400")
                self.end_headers()
                seed = state["seed"]
                if storage == "opfs" and seed == "live-reload":
                    state["seed"] = "live-recovered"
                self.wfile.write(storage_page(seed).encode())
                return
            script = ""
            if state["seed"]:
                self.send_header("Set-Cookie", "watra_persistent=fixture; Path=/; HttpOnly; Max-Age=86400")
                self.send_header("Set-Cookie", "watra_session=fixture; Path=/; HttpOnly")
                script = 'localStorage.setItem("watra_recovery", "fixture");'
            self.end_headers()
            self.wfile.write(f"""<!doctype html><title>Session recovery</title><script>
{script}
fetch("/report", {{ method: "POST", body: localStorage.getItem("watra_recovery") || "" }});
</script>""".encode())

        def do_POST(self):
            if self.path != "/report":
                self.send_error(404)
                return
            length = int(self.headers.get("Content-Length", 0))
            if not 0 <= length <= 64:
                self.send_error(400)
                return
            payload = self.rfile.read(length)
            if storage == "account":
                cookie = SimpleCookie(self.headers.get("Cookie", "")).get("account")
                report = (cookie.value if cookie else "", payload)
                if state.get("identify_panes"):
                    report = (self.headers.get("X-Fixture-Pane"), report)
                state["reports"].put(report)
            elif storage_page is not None or storage in ("navigation", "history-titles", "tab-scroll", "zoom"):
                state["reports"].put(payload)
            elif storage == "split-view":
                state["reports"].put((json.loads(payload), self.headers.get("Cookie", "")))
            else:
                cookies = SimpleCookie(self.headers.get("Cookie", ""))
                present = {name for name in COOKIE_NAMES if name in cookies and cookies[name].value == "fixture"}
                state["reports"].put((payload == b"fixture", present))
            self.send_response(204)
            self.end_headers()

    with FixtureServer(("127.0.0.1", 0), Fixture) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/", state
        finally:
            server.shutdown()
            thread.join()


def seed_session(directory, url):
    profile, first_space, second_space = (str(uuid4()) for _ in range(3))
    directory.mkdir(mode=0o700)
    write_snapshot(directory, 1, {
        "version": 1,
        "profile_id": profile,
        "active_space_id": first_space,
        "spaces": [
            {
                "id": space,
                "name": f"Fixture space {index}",
                "active_tab_id": index,
                "tabs": [{"id": str(uuid4()), "runtime_id": index, "title": "Fixture", "url": url}],
            }
            for index, space in enumerate((first_space, second_space), start=1)
        ],
        "next_tab_id": 3,
    })
    return directory / "profiles" / profile / "cef" / first_space, second_space


def write_snapshot(directory, generation, session):
    snapshot = directory / f"session-{generation:020}.json"
    snapshot.write_text(json.dumps(session))
    snapshot.chmod(0o600)
    return snapshot


def select_space(directory, space, active_tab_id=None, *, first_url=None):
    latest = max(directory.glob("session-*.json"))
    generation = int(latest.stem.removeprefix("session-"))
    session = json.loads(latest.read_text())
    session["active_space_id"] = space
    selected = next(saved for saved in session["spaces"] if saved["id"] == space)
    if first_url is not None:
        selected["tabs"][0]["url"] = first_url
    if active_tab_id is not None:
        selected["active_tab_id"] = active_tab_id
    write_snapshot(directory, generation + 1, session)


@contextmanager
def run_app(executable, root, phase, *, arguments=(), **environment_overrides):
    environment = dict(os.environ, WATRA_DEV_PROFILE_DIR=str(root), TMPDIR=str(root))
    environment.update(environment_overrides)
    environment["WATRA_BACKGROUND_FIXTURE"] = "1"
    # AppKit can prompt to reopen windows after repeated forced stops of the fixture.
    command = [
        executable, "-ApplePersistenceIgnoreState", "YES", "--watra-dev-profile",
        "--disable-background-networking", "--disable-component-update", *arguments,
    ]
    with (root / f"{phase}.log").open("w+") as log:
        with subprocess.Popen(
            command, env=environment, stdin=subprocess.PIPE, stdout=log, stderr=log,
            start_new_session=True,
        ) as process:
            try:
                yield process
            except Exception:
                log.seek(0)
                print(log.read()[-3000:])
                diagnostics = root / "Development/Logs/watra.log"
                if diagnostics.is_file():
                    print(diagnostics.read_text(errors="replace")[-2000:])
                raise
            finally:
                if process.poll() is None:
                    try:
                        os.killpg(process.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                status = process.wait(timeout=10)
                if status == FOREGROUND_EXIT:
                    raise RuntimeError(f"{phase}: Watra became active or showed a window")


def await_report(reports, process):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"Watra exited before loading the fixture (status {process.returncode})")
        try:
            return reports.get(timeout=0.1)
        except Empty:
            continue
    raise TimeoutError("Watra did not load the fixture within 15 seconds")


def await_log_event(log, event, process, *, offset=0):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline and process.poll() is None:
        if log.is_file():
            with log.open() as stream:
                stream.seek(offset)
                match = next((line for line in stream if event in line), None)
            if match:
                return match
        time.sleep(0.05)
    raise RuntimeError(f"Watra did not report {event}")


def failure_attempts(log, interval_ms):
    timestamps = []
    for line in log.read_text().splitlines():
        if "space.cache.failed" in line:
            timestamp = line.split(" ", 1)[0]
            seconds, milliseconds = timestamp.split(".", 1)
            timestamps.append(int(seconds) * 1000 + int(milliseconds))
    if not timestamps:
        raise RuntimeError("Watra did not record the unavailable cache")
    return sum(timestamp - timestamps[0] < interval_ms for timestamp in timestamps)


def read_preferences(profile):
    preferences = {}
    for path in (profile / "Preferences", profile / "Secure Preferences"):
        if path.is_file():
            data = json.loads(path.read_text())
            preferences[path.name] = {
                "restore_on_startup": data.get("session", {}).get("restore_on_startup"),
                "exit_type": data.get("profile", {}).get("exit_type"),
            }
    return preferences


def read_cookie_names(profile):
    cookie_names = set()
    for path in profile.rglob("Cookies"):
        with sqlite3.connect(path.as_uri() + "?mode=ro", uri=True) as db:
            cookie_names.update(name for (name,) in db.execute(
                "SELECT name FROM cookies WHERE name IN (?, ?)", tuple(sorted(COOKIE_NAMES))
            ))
    return cookie_names


def exercise(executable, delay, require_local_storage):
    with TemporaryDirectory(prefix="watra-recovery-") as temporary, serve_fixture() as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        profile, second_space = seed_session(directory, url)
        with run_app(executable, root, "initial") as process:
            storage, cookies = await_report(state["reports"], process)
            if not storage or cookies != COOKIE_NAMES:
                raise RuntimeError("The fixture could not set its synthetic site data")
            time.sleep(delay)
            if process.poll() is not None:
                raise RuntimeError("Watra exited before the forced termination")

        preferences, on_disk = read_preferences(profile), read_cookie_names(profile)
        print(f"{delay:g}s before restart: cookies={sorted(on_disk)}, preferences={preferences}", flush=True)
        if on_disk != COOKIE_NAMES:
            raise RuntimeError("Both fixture cookies must reach disk before testing recovery")
        state["seed"] = False
        state["reports"] = Queue()
        with run_app(executable, root, "restored") as process:
            storage, restored = await_report(state["reports"], process)
        print(f"{delay:g}s after restart: cookies={sorted(restored)}, localStorage={storage}", flush=True)
        if restored != COOKIE_NAMES or (require_local_storage and not storage):
            diagnostics = directory / "Logs/watra.log"
            if diagnostics.is_file():
                print(diagnostics.read_text()[-3000:])
            raise RuntimeError("The first space did not restore the expected site data")

        select_space(directory, second_space)
        state["reports"] = Queue()
        with run_app(executable, root, "second-space") as process:
            storage, cookies = await_report(state["reports"], process)
        if storage or cookies:
            raise RuntimeError("The second space received site data belonging to the first space")
        print(f"{delay:g}s same origin in a second space: no cookie or localStorage leakage", flush=True)


def exercise_duplicate_tab(executable):
    with TemporaryDirectory(prefix="watra-duplicate-") as temporary, serve_fixture() as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        profile, second_space = seed_session(directory, url)
        session = json.loads(next(directory.glob("session-*.json")).read_text())
        first, second = session["spaces"]
        original_tabs = {space["id"]: space["tabs"][0]["id"] for space in session["spaces"]}
        second["tabs"][0]["id"] = first["tabs"][0]["id"].replace("-", "")
        session["active_space_id"] = second_space
        rejected = write_snapshot(directory, 2, session)
        original_bytes = rejected.read_bytes()

        with run_app(executable, root, "duplicate-tab") as process:
            storage, cookies = await_report(state["reports"], process)
            wait_for_navigation_snapshot(directory, process, 10, title="Session recovery")
            if not storage or cookies != COOKIE_NAMES:
                raise RuntimeError("The recovered Space could not set its site data")
            time.sleep(8)

        if read_cookie_names(profile) != COOKIE_NAMES:
            raise RuntimeError("The recovered Space did not persist both cookies")

        latest = json.loads(max(directory.glob("session-*.json")).read_text())
        restored_tabs = {space["id"]: space["tabs"][0]["id"] for space in latest["spaces"]}
        if (
            latest["active_space_id"] != first["id"]
            or restored_tabs != original_tabs
            or rejected.read_bytes() != original_bytes
        ):
            raise RuntimeError("Recovery lost the original Space, tab identity or rejected snapshot")

        select_space(directory, second_space)
        state["seed"] = False
        state["reports"] = Queue()
        with run_app(executable, root, "other-space") as process:
            storage, cookies = await_report(state["reports"], process)
        if storage or cookies:
            raise RuntimeError("Site data crossed Spaces after duplicate tab recovery")
        select_space(directory, first["id"])
        state["reports"] = Queue()
        with run_app(executable, root, "original-space") as process:
            storage, cookies = await_report(state["reports"], process)
        if not storage or cookies != COOKIE_NAMES:
            raise RuntimeError("The original Space lost site data after duplicate tab recovery")
        print("Duplicate tab UUID: restored original tabs and preserved Space isolation", flush=True)


def exercise_storage_retry(executable):
    with TemporaryDirectory(prefix="watra-retry-") as temporary, serve_fixture() as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        profile, _ = seed_session(directory, url)
        unrelated_cache = root / "unrelated-cache"
        unrelated_cache.mkdir()
        profile.parent.mkdir(parents=True)
        profile.symlink_to(unrelated_cache, target_is_directory=True)

        log = directory / "Logs/watra.log"
        with run_app(executable, root, "blocked-cache") as process:
            await_log_event(log, "space.storage_notice.shown", process)

            time.sleep(2.3)
            attempts = failure_attempts(log, interval_ms=2300)
            print(f"Unavailable cache: {attempts} attempts in 2.3 seconds", flush=True)
            if attempts > 2:
                raise RuntimeError("Watra retried the unavailable cache too frequently")
            if not state["reports"].empty() or list(unrelated_cache.iterdir()):
                raise RuntimeError("Watra used the linked cache while the Space was unavailable")

            profile.unlink()
            storage, cookies = await_report(state["reports"], process)
            await_log_event(log, "space.storage_notice.cleared", process)
            if not storage or cookies != COOKIE_NAMES:
                raise RuntimeError("The original space did not recover when its cache became available")
            print("The original space recovered without restarting Watra", flush=True)


def exercise_invalid_snapshots(executable):
    with TemporaryDirectory(prefix="watra-invalid-") as temporary:
        root = Path(temporary).resolve()
        directory = root / "Development"
        profile, _ = seed_session(directory, None)
        oldest = next(directory.glob("session-*.json"))
        backup = oldest.read_bytes()
        session = json.loads(backup)
        first, second = session["spaces"]
        second["tabs"][0]["id"] = first["tabs"][0]["id"].replace("-", "")
        latest = write_snapshot(directory, 2, session)
        oldest.write_bytes(b'{"version":')
        originals = {path: path.read_bytes() for path in (oldest, latest)}

        # Explicit development roots must fail closed before CEF starts.
        with run_app(executable, root, "invalid-snapshots") as process:
            status = process.wait(timeout=5)
            output = (root / "invalid-snapshots.log").read_text()
            if status != 0 or "no valid Watra session snapshot" not in output:
                raise RuntimeError(f"Expected rejection of the invalid session: {output}")
        if (directory / "profiles").exists() or list(root.glob("watra-cef-*")):
            raise RuntimeError("The rejected session created profile or cache data")
        if {path: path.read_bytes() for path in directory.glob("session-*.json")} != originals:
            raise RuntimeError("The rejected session changed the saved snapshots")

        oldest.write_bytes(backup)
        with run_app(executable, root, "repaired") as process:
            await_log_event(directory / "Logs/watra.log", "cef.browser.created", process)
        if not profile.is_dir() or latest.read_bytes() != originals[latest]:
            raise RuntimeError("Recovery lost the original Space or overwrote the invalid snapshot")
        print("Watra preserved both invalid snapshots and reopened the repaired Space", flush=True)


def exercise_temporary_profile(executable):
    with TemporaryDirectory(prefix="watra-temporary-") as temporary, serve_fixture() as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        profile, second_space = seed_session(directory, url)
        with run_app(executable, root, "before-outage") as process:
            storage, cookies = await_report(state["reports"], process)
            if not storage or cookies != COOKIE_NAMES:
                raise RuntimeError("The original Space could not set its site data")
            time.sleep(8)
        if read_cookie_names(profile) != COOKIE_NAMES:
            raise RuntimeError("The original Space did not persist both cookies")

        def snapshots():
            return {path: path.read_bytes() for path in directory.glob("session-*.json")}

        originals = snapshots()
        profiles = directory / "profiles"
        saved = profiles.rename(root / "saved-profiles")
        profiles.write_text("fixture")
        state["seed"] = False
        state["reports"] = Queue()
        log = directory / "Logs/watra.log"
        log.rename(root / "before-outage.log")
        with run_app(executable, root, "temporary-profile") as process:
            await_log_event(log, "session.profile.unavailable", process)
            event = await_log_event(log, "space.context.isolated storage=memory", process)
            space_id = event.rsplit("id=", 1)[1]
            await_log_event(log, "cef.browser.created", process)

        cache_roots = list(root.glob("watra-cef-*"))
        if len(cache_roots) != 1:
            raise RuntimeError("The temporary CEF installation cache must stay within the fixture")
        # CEF can still write installation data to root_cache_path.
        if (cache_roots[0] / space_id).exists():
            raise RuntimeError("The temporary space acquired a persistent cache directory")
        if snapshots() != originals or not state["reports"].empty():
            raise RuntimeError("The temporary run changed the session or loaded a saved tab")

        profiles.unlink()
        saved.rename(profiles)
        with run_app(executable, root, "after-outage") as process:
            storage, cookies = await_report(state["reports"], process)
        if not storage or cookies != COOKIE_NAMES:
            raise RuntimeError("The original Space lost site data after the profile outage")

        select_space(directory, second_space)
        state["reports"] = Queue()
        with run_app(executable, root, "other-space") as process:
            storage, cookies = await_report(state["reports"], process)
        if storage or cookies:
            raise RuntimeError("Site data crossed Spaces after the profile outage")
        print("Temporary profile preserved snapshots and Space isolation across recovery", flush=True)


def exercise_profile_lock(executable):
    with TemporaryDirectory(prefix="watra-profile-lock-") as temporary:
        root = Path(temporary).resolve()
        owner_root = root / "owner"
        independent_root = root / "independent"
        for profile in (owner_root, independent_root):
            profile.mkdir(mode=0o700)
            seed_session(profile / "Development", None)

        created = "CEF browser created for tab 1"
        with run_app(executable, owner_root, "owner") as owner:
            await_log_event(owner_root / "owner.log", created, owner)
            with run_app(executable, owner_root, "contender") as contender:
                status = contender.wait(timeout=5)
                output = (owner_root / "contender.log").read_text()
                if status != 0 or "Watra profile is already open" not in output or created in output:
                    raise RuntimeError(f"Second instance did not reject the locked profile: {output}")

            with run_app(executable, independent_root, "independent") as independent:
                await_log_event(independent_root / "independent.log", created, independent)
                if owner.poll() is not None:
                    raise RuntimeError("The original instance exited while holding the profile lock")

        with run_app(executable, owner_root, "reopened") as reopened:
            await_log_event(owner_root / "reopened.log", created, reopened)
        print("The same profile rejected a second instance, an independent profile opened, and the original reopened after a forced stop", flush=True)


def exercise_profile_files(executable):
    with TemporaryDirectory(prefix="watra-profile-files-") as temporary, serve_fixture() as (url, state):
        root = Path(temporary).resolve()
        profile_root = root / "owner"
        foreign_root = root / "foreign"
        profile_root.mkdir(mode=0o700)
        foreign_root.mkdir(mode=0o700)
        directory = profile_root / "Development"
        foreign_directory = foreign_root / "Development"
        owner_cache, _ = seed_session(directory, url)
        foreign_cache, _ = seed_session(foreign_directory, url + "foreign")
        foreign_snapshot = next(foreign_directory.glob("session-*.json"))
        foreign_session = foreign_snapshot.read_bytes()
        snapshot_link = directory / "session-00000000000000000002.json"
        os.link(foreign_snapshot, snapshot_link)
        pipe = directory / "session-00000000000000000003.json"
        os.mkfifo(pipe, mode=0o600)

        owner_profile = owner_cache.parent.parent
        owner_profile.mkdir(parents=True, mode=0o700)
        foreign_history = foreign_directory / "history.sqlite3"
        with sqlite3.connect(foreign_history) as db:
            db.execute("CREATE TABLE fixture (value TEXT)")
        foreign_db = foreign_history.read_bytes()
        os.link(foreign_history, owner_profile / "history.sqlite3")

        log = directory / "Logs/watra.log"
        with run_app(executable, profile_root, "validate-files") as process:
            await_log_event(log, "history.open.failed", process)
            storage, cookies = await_report(state["reports"], process)
            if not storage or cookies != COOKIE_NAMES:
                raise RuntimeError("The owner Space did not open its own page and storage")
        if (directory / "profiles" / foreign_cache.parent.parent.name).exists():
            raise RuntimeError("The owner profile used the linked foreign snapshot")
        if not pipe.is_fifo() or foreign_snapshot.read_bytes() != foreign_session or foreign_history.read_bytes() != foreign_db:
            raise RuntimeError("The owner profile changed an unrelated file")

        lock = directory / "session.lock"
        lock.unlink()
        foreign_lock = foreign_directory / "session.lock"
        foreign_lock.write_bytes(b"fixture lock")
        os.link(foreign_lock, lock)
        with run_app(executable, profile_root, "linked-lock") as process:
            status = process.wait(timeout=5)
        output = (profile_root / "linked-lock.log").read_text()
        if status != 0 or "Watra profile files must be independent regular files" not in output:
            raise RuntimeError(f"Watra did not reject the linked profile lock: {output}")
        print("Watra bypassed invalid snapshot entries and refused shared history and lock files", flush=True)


def exercise_zoom(executable):
    with TemporaryDirectory(prefix="watra-zoom-") as temporary, serve_fixture(storage="zoom") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first, second = seed_session(directory, url)

        def measure(process, command=None):
            if command:
                send_fixture_command(process, command)
            return float(await_report(state["reports"], process))

        def quit_app(process):
            send_fixture_command(process, b"X")
            if process.wait(timeout=20):
                raise RuntimeError("Normal exit failed")

        with run_app(executable, root, "zoom-in") as process:
            base = measure(process)
            larger = measure(process, b"+")
            if larger <= base:
                raise RuntimeError("Zoom In did not increase the page scale")
            quit_app(process)
        for phase, space, address, expected in [
            ("other-space", second, url, base),
            ("other-host", first.name, url.replace("127.0.0.1", "localhost"), base),
            ("same-host", first.name, url, larger),
            ("after-reset", first.name, url, base),
        ]:
            select_space(directory, space, first_url=address)
            with run_app(executable, root, phase) as process:
                actual = measure(process)
                if actual != expected:
                    raise RuntimeError(f"{phase}: expected scale {expected}, got {actual}")
                if phase == "same-host":
                    if measure(process, b"-") != base or measure(process, b"-") >= base:
                        raise RuntimeError("Zoom Out did not reduce the page scale")
                    if measure(process, b"0") != base:
                        raise RuntimeError("Reset did not restore the page scale")
                quit_app(process)
        print("Page zoom persisted per host and Space and reset to the default", flush=True)


def exercise_popup(executable):
    with TemporaryDirectory(prefix="watra-popup-") as temporary, serve_fixture(storage="popup") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first_cache, second_space = seed_session(directory, url)
        state["seed"] = True
        popup_cookie = {"watra_session"}
        with run_app(executable, root, "unsolicited-popup") as process:
            _, cookies = await_report(state["reports"], process)
            if cookies:
                raise RuntimeError("The unsolicited popup was allowed to load")
        with run_app(executable, root, "popup", arguments=("--disable-popup-blocking",)) as process:
            _, cookies = await_report(state["reports"], process)
            if cookies != popup_cookie:
                raise RuntimeError("The popup did not set its fixture cookie")
            time.sleep(2)

        history = first_cache.parent.parent / "history.sqlite3"
        with sqlite3.connect(history.as_uri() + "?mode=ro", uri=True) as db:
            visit = db.execute("SELECT 1 FROM visits WHERE url = ?", (url + "popup",)).fetchone()
        if visit:
            raise RuntimeError("The popup was recorded as a visit in the opener tab")

        state["seed"] = False
        with run_app(executable, root, "restore-popup-cookie") as process:
            _, cookies = await_report(state["reports"], process)
        if cookies != popup_cookie:
            raise RuntimeError("The opener's Space did not restore the popup cookie")
        select_space(directory, second_space)
        with run_app(executable, root, "second-space") as process:
            _, cookies = await_report(state["reports"], process)
        if cookies:
            raise RuntimeError("The second space received cookies set in the popup")
        print("The popup cookie recovered in the opener's Space and the popup did not appear in the tab's history", flush=True)


def wait_for_navigation_snapshot(directory, process, timeout, *, title=None, url=None):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline and process.poll() is None:
        try:
            path = max(directory.glob("session-*.json"))
            tab = json.loads(path.read_text())["spaces"][0]["tabs"][0]
        except FileNotFoundError:
            # The saver can remove an older snapshot after it was listed.
            continue
        if (title is None or tab["title"] == title) and (url is None or tab["url"] == url):
            return
        time.sleep(0.01)
    raise RuntimeError("The expected navigation checkpoint did not reach disk")


def exercise_navigation(executable):
    with TemporaryDirectory(prefix="watra-navigation-") as temporary, serve_fixture(storage="navigation") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        seed_session(directory, url)
        with run_app(executable, root, "navigation") as process:
            wait_for_navigation_snapshot(directory, process, 10, title="Navigation source")
            state["advance"].set()
            wait_for_navigation_snapshot(directory, process, 0.4, url=url + "visited")
            if not state["asset_requested"].wait(timeout=1) or not state["reports"].empty():
                raise RuntimeError("The navigation fixture did not hold the slow resource open")

        state["advance"].clear()
        state["release_asset"].set()
        state["reports"] = Queue()
        with run_app(executable, root, "restore-navigation") as process:
            if await_report(state["reports"], process) != b"visited":
                raise RuntimeError("The active tab did not restore its last committed navigation")
            wait_for_navigation_snapshot(directory, process, 10, title="Visit ready")
            state["advance_location"].set()
            wait_for_navigation_snapshot(
                directory, process, 0.4, title="Visit ready", url=url + "visited#tab-state",
            )
        print("The active tab restored the redirected address even though a resource was still loading when Watra stopped", flush=True)
        state["advance_location"].clear()
        with run_app(executable, root, "restore-location") as process:
            if await_report(state["reports"], process) != b"visited#tab-state":
                raise RuntimeError("The active tab did not restore its same-document address change")
            state["advance_failure"].set()
            if not state["failed_destination_requested"].wait(timeout=5):
                raise RuntimeError("The active tab did not attempt the failing navigation")
            wait_for_navigation_snapshot(directory, process, 5, url=url + "dropped")
        print("The active tab restored a same-document address change after a forced stop", flush=True)

        state["failed_destination_online"].set()
        with run_app(executable, root, "restore-after-failed-navigation") as process:
            if await_report(state["reports"], process) != b"destination-online":
                raise RuntimeError("The tab did not restore its committed error-page address")
        print("A committed error-page address loaded normally when its destination came back online", flush=True)


def exercise_checkpoint_retry(executable):
    with TemporaryDirectory(prefix="watra-checkpoint-retry-") as temporary, serve_fixture(storage="navigation") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        seed_session(directory, url)
        log = directory / "Logs/watra.log"
        with run_app(executable, root, "checkpoint-retry") as process:
            wait_for_navigation_snapshot(directory, process, 10, title="Navigation source", url=url)
            previous = max(directory.glob("session-*.json"))
            before_bytes = previous.read_bytes()
            before = json.loads(before_bytes)
            generation = int(previous.stem.removeprefix("session-"))
            blocked = directory / f"session-{generation + 1:020}.json"
            blocked.mkdir()
            state["release_asset"].set()
            state["advance"].set()
            if await_report(state["reports"], process) != b"visited":
                raise RuntimeError("The page did not finish loading with a blocked checkpoint")
            await_log_event(log, "session.save.failed=", process)
            if previous.read_bytes() != before_bytes:
                raise RuntimeError("The failed checkpoint changed the last complete snapshot")

            blocked.rmdir()
            await_log_event(log, "session.save.recovered", process)
            wait_for_navigation_snapshot(directory, process, 10, title="Visit ready", url=url + "visited")
            after = json.loads(max(directory.glob("session-*.json")).read_text())
            if (
                after["active_space_id"] != before["active_space_id"]
                or after["spaces"][0]["tabs"][0]["id"] != before["spaces"][0]["tabs"][0]["id"]
                or after["spaces"][1] != before["spaces"][1]
            ):
                raise RuntimeError("Checkpoint retry changed the tab or another Space")

        state["advance"].clear()
        with run_app(executable, root, "restored-checkpoint") as process:
            if await_report(state["reports"], process) != b"visited":
                raise RuntimeError("The tab did not restore the page from the retried checkpoint")
        print("The blocked autosave preserved the last snapshot, then retried and restored the new address", flush=True)


def exercise_history_titles(executable):
    with TemporaryDirectory(prefix="watra-history-titles-") as temporary, serve_fixture(storage="history-titles") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        cache, _ = seed_session(directory, url)
        seeded = json.loads(max(directory.glob("session-*.json")).read_text())
        tab_id = seeded["spaces"][0]["tabs"][0]["id"]
        history = cache.parent.parent / "history.sqlite3"

        with run_app(executable, root, "history-titles") as process:
            if await_report(state["reports"], process) != b"1":
                raise RuntimeError("History fixture did not load the first page version")
            with closing(sqlite3.connect(history.as_uri() + "?mode=ro", uri=True)) as db:
                def await_visits(version):
                    deadline = time.monotonic() + 5
                    while time.monotonic() < deadline and process.poll() is None:
                        rows = db.execute(
                            "SELECT space_id, tab_id, title FROM visits WHERE url = ? ORDER BY rowid",
                            (url + "same",),
                        ).fetchall()
                        if len(rows) == version and rows[-1][-1] == f"Page version {version}":
                            return rows
                        time.sleep(0.02)
                    raise RuntimeError(f"History visit for page version {version} did not receive its title")

                if await_visits(1) != [(cache.name, tab_id, "Page version 1")]:
                    raise RuntimeError("The initial visit had the wrong Space or tab identity")
                state["reload"].set()
                if await_report(state["reports"], process) != b"2":
                    raise RuntimeError("History fixture did not reload the same URL")
                if await_visits(2) != [
                    (cache.name, tab_id, "Page version 1"),
                    (cache.name, tab_id, "Page version 2"),
                ]:
                    raise RuntimeError("Reload altered or reassigned the original visit")
        print("Reloading one URL preserved both visit titles in the original Space and tab", flush=True)


def renderer_children(process):
    listing = subprocess.run(
        ["/bin/ps", "-ax", "-o", "pid=,ppid=,pgid=,command="],
        capture_output=True, text=True, check=True,
    )
    renderers = set()
    for line in listing.stdout.splitlines():
        fields = line.split(None, 3)
        if len(fields) == 4:
            pid, parent, group, command = fields
            if int(parent) == int(group) == process.pid and "--type=renderer" in command.split():
                renderers.add(int(pid))
    return renderers


def only_renderer_child(process):
    renderers = list(renderer_children(process))
    if len(renderers) != 1 or os.getpgid(renderers[0]) != process.pid:
        raise RuntimeError(f"Expected exactly one renderer in the fixture, found {len(renderers)}")
    return renderers[0]


def exercise_renderer_crash(executable):
    with TemporaryDirectory(prefix="watra-renderer-crash-") as temporary, serve_fixture() as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first_cache, second_space = seed_session(directory, url)
        seeded = json.loads(max(directory.glob("session-*.json")).read_text())
        log = directory / "Logs/watra.log"
        arguments = ("--disable-features=SpareRendererForSitePerProcess",)
        with run_app(executable, root, "renderer-crash", arguments=arguments) as process:
            _, cookies = await_report(state["reports"], process)
            if cookies != COOKIE_NAMES:
                raise RuntimeError("The fixture could not set both cookie types")
            wait_for_navigation_snapshot(directory, process, 10, title="Session recovery", url=url)
            state["seed"] = False
            os.kill(only_renderer_child(process), signal.SIGKILL)
            await_log_event(log, "tab.renderer.stopped id=1", process)
            try:
                state["reports"].get(timeout=1)
            except Empty:
                pass
            else:
                raise RuntimeError("Watra automatically reloaded the page after the renderer stopped")
            if process.poll() is not None:
                raise RuntimeError("Watra exited after its renderer stopped")

        restored = json.loads(max(directory.glob("session-*.json")).read_text())
        if restored["active_space_id"] != first_cache.name or any(
            saved["id"] != initial["id"]
            or saved["active_tab_id"] != initial["active_tab_id"]
            or [(tab["id"], tab["url"]) for tab in saved["tabs"]] !=
               [(tab["id"], tab["url"]) for tab in initial["tabs"]]
            for saved, initial in zip(restored["spaces"], seeded["spaces"], strict=True)
        ):
            raise RuntimeError("The renderer stop changed the saved tab or Space identity")

        with run_app(executable, root, "restart-after-renderer-crash") as process:
            _, cookies = await_report(state["reports"], process)
            if cookies != COOKIE_NAMES:
                raise RuntimeError("The original Space lost its cookies after the renderer stopped")
        select_space(directory, second_space)
        with run_app(executable, root, "second-space-after-renderer-crash") as process:
            _, cookies = await_report(state["reports"], process)
            if cookies:
                raise RuntimeError("The second Space received the original Space's cookies")
        print("A stopped renderer left Watra running, preserved both tabs, and kept cookies in the original Space", flush=True)


def send_fixture_command(process, command):
    if process.poll() is not None:
        raise RuntimeError("The fixture exited before receiving the command")
    process.stdin.write(command)
    process.stdin.flush()


def exercise_split_opfs(executable):
    with (
        TemporaryDirectory(prefix="watra-split-opfs-") as temporary,
        serve_fixture(storage="opfs") as (url, state),
    ):
        root = Path(temporary).resolve()
        directory = root / "Development"
        profile, second = seed_session(directory, url)
        session = json.loads(next(directory.glob("session-*.json")).read_text())
        first = session["spaces"][0]
        first["tabs"].append(dict(id=str(uuid4()), runtime_id=3, title="Right", url=url))
        first["split_view"] = dict(left=1, right=3, left_share=50)
        session["next_tab_id"] = 4
        write_snapshot(directory, 2, session)

        # Both panes race for the same lock. Keep the winner open until the
        # other document has reported its attempt, regardless of load order.
        state["seed"] = "live-first"
        with run_app(executable, root, "split-writers") as process:
            try:
                reports = {await_report(state["reports"], process) for _ in range(2)}
                if reports != {b"writer-pending", b"error|NoModificationAllowedError"}:
                    raise RuntimeError(f"Unexpected split OPFS lock results: {reports!r}")
            finally:
                state["release_writer"].set()
            committed = await_report(state["reports"], process)
            if committed != b"missing|live-first":
                raise RuntimeError(f"Unexpected split OPFS commit: {committed!r}")

        state["seed"] = None
        for space, count, expected in (
            (second, 1, b"missing|missing"),
            (profile.name, 2, b"live-first|live-first"),
        ):
            select_space(directory, space)
            with run_app(executable, root, f"restore-{space}") as process:
                for _ in range(count):
                    actual = await_report(state["reports"], process)
                    if actual != expected:
                        raise RuntimeError(f"Unexpected split OPFS data: {actual!r}, expected {expected!r}")
        print("Split panes shared one exclusive OPFS lock and kept the file in their Space", flush=True)


def exercise_live_opfs(executable):
    with (
        TemporaryDirectory(prefix="watra-live-opfs-") as temporary,
        serve_fixture(storage="opfs") as (url, state),
    ):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first, second = seed_session(directory, url)

        def expect(process, expected):
            actual = await_report(state["reports"], process)
            if actual != expected:
                raise RuntimeError(f"Unexpected live OPFS report: {actual!r}, expected {expected!r}")

        def switch_to(process, target):
            # Send one toggle only. A delayed checkpoint must not switch us back.
            send_fixture_command(process, b"N")
            deadline = time.monotonic() + 4
            while time.monotonic() < deadline:
                latest = max(directory.glob("session-*.json"))
                if json.loads(latest.read_text())["active_space_id"] == target:
                    return
                if process.poll() is not None:
                    break
                time.sleep(0.05)
            raise RuntimeError("The live OPFS fixture did not switch to the target Space")

        state["seed"] = "live-first"
        with run_app(executable, root, "overlap") as process:
            try:
                expect(process, b"writer-pending")
                state["seed"] = "live-second"
                switch_to(process, second)
                expect(process, b"missing|live-second")
            finally:
                state["release_writer"].set()
            expect(process, b"missing|live-first")

        def verify_files(phase, active, first_marker, second_marker):
            # Leave the crash snapshot untouched so startup must restore the right Space.
            state["seed"] = None
            markers = {first.name: first_marker, second: second_marker}
            other = first.name if active == second else second
            with run_app(executable, root, f"restore-{phase}") as process:
                expect(process, markers[active] + b"|" + markers[active])
                switch_to(process, other)
                expect(process, markers[other] + b"|" + markers[other])

        verify_files("baseline", second, b"live-first", b"live-second")

        def crash_during_writes(phase, source, target, original, other, update=None):
            select_space(directory, source)
            state["seed"] = "live-interrupt"
            with run_app(executable, root, phase) as process:
                expect(process, original + b"|" + original + b"|pending")
                state["seed"] = update or "live-interrupt"
                switch_to(process, target)
                result = update.encode() if update else other + b"|pending"
                expect(process, other + b"|" + result)
            if process.returncode != -signal.SIGKILL:
                raise RuntimeError(f"Watra exited before the forced stop during {phase}")

        crash_during_writes("both-pending", first.name, second, b"live-first", b"live-second")
        verify_files("both-pending", second, b"live-first", b"live-second")

        # Reverse the roles to check that each Space can reacquire its lock after a crash.
        crash_during_writes("commit-second", first.name, second, b"live-first", b"live-second", "live-new-b")
        verify_files("commit-second", second, b"live-first", b"live-new-b")
        crash_during_writes("commit-first", second, first.name, b"live-new-b", b"live-first", "live-new-a")
        verify_files("commit-first", first.name, b"live-new-a", b"live-new-b")

        def crash_renderer(phase, victim_tab, before_a, before_b, update, *, recovery=None):
            select_space(directory, first.name)
            state["release_writer"].clear()

            def writer(tab, before):
                if tab == victim_tab:
                    return "live-interrupt", before + b"|" + before + b"|pending"
                return update, b"writer-pending"

            state["seed"], first_report = writer(1, before_a)
            arguments = ("--disable-features=SpareRendererForSitePerProcess",)
            with run_app(executable, root, phase, arguments=arguments) as process:
                try:
                    expect(process, first_report)
                    first_pid = only_renderer_child(process)
                    state["seed"], second_report = writer(2, before_b)
                    switch_to(process, second)
                    expect(process, second_report)
                    children = renderer_children(process)
                    if len(children) != 2 or first_pid not in children:
                        raise RuntimeError("Could not identify both fixture renderers")
                    second_pid, = children - {first_pid}
                    victim = first_pid if victim_tab == 1 else second_pid
                    if os.getpgid(victim) != process.pid:
                        raise RuntimeError("Renderer is outside the fixture process group")
                    log = directory / "Logs/watra.log"
                    offset = log.stat().st_size if log.exists() else 0
                    os.kill(victim, signal.SIGKILL)
                    await_log_event(log, f"tab.renderer.stopped id={victim_tab}", process, offset=offset)
                    if recovery:
                        # Keep the surviving writer open until the reloaded page commits.
                        state["seed"] = recovery
                        if victim_tab == 1:
                            switch_to(process, first.name)
                        send_fixture_command(process, b"R")
                        previous = before_a if victim_tab == 1 else before_b
                        expect(process, previous + b"|" + recovery.encode())
                finally:
                    state["release_writer"].set()
                original = before_b if victim_tab == 1 else before_a
                expect(process, original + b"|" + update.encode())

        crash_renderer("background-crash", 1, b"live-new-a", b"live-new-b", "live-survivor-b")
        verify_files("background-crash", second, b"live-new-a", b"live-survivor-b")
        crash_renderer("active-crash", 2, b"live-new-a", b"live-survivor-b", "live-survivor-a")
        verify_files("active-crash", second, b"live-survivor-a", b"live-survivor-b")
        crash_renderer(
            "active-reload", 2, b"live-survivor-a", b"live-survivor-b",
            "live-survivor-a2", recovery="live-recovered-b",
        )
        verify_files("active-reload", second, b"live-survivor-a2", b"live-recovered-b")
        crash_renderer(
            "background-reload", 1, b"live-survivor-a2", b"live-recovered-b",
            "live-survivor-b2", recovery="live-recovered-a",
        )
        verify_files("background-reload", first.name, b"live-recovered-a", b"live-survivor-b2")
        print("Spaces retained committed OPFS writes after browser and renderer stops", flush=True)


def account_page(seed):
    return """<!doctype html><title>Account storage</title><script>
(async () => {
    const seed = %s;
    const root = await navigator.storage.getDirectory();
    if (seed) {
        localStorage.setItem("account", seed);
        const file = await root.getFileHandle("account", {create: true});
        const writer = await file.createWritable();
        await writer.write(seed);
        await writer.close();
    }
    let saved = "";
    try {
        const handle = await root.getFileHandle("account");
        saved = await (await handle.getFile()).text();
    } catch (error) {
        if (error.name !== "NotFoundError") throw error;
    }
    const cache = await caches.open("account");
    if (seed) await cache.put("/offline", new Response(seed));
    const cached = await (await cache.match("/offline"))?.text();
    const indexed = await new Promise((resolve, reject) => {
        const open = indexedDB.open("account", 1);
        open.onerror = reject;
        open.onupgradeneeded = () => open.result.createObjectStore("data");
        open.onsuccess = () => {
            const db = open.result;
            const tx = db.transaction("data", "readwrite", {durability: "strict"});
            tx.onabort = reject;
            const store = tx.objectStore("data");
            if (seed) store.put(seed, "account");
            const read = store.get("account");
            tx.oncomplete = () => {
                db.close();
                resolve(read.result);
            };
        };
    });
    const body = [localStorage.getItem("account"), saved, cached, indexed].join("|");
    await fetch("/report", {method:"POST", body, headers:{"X-Fixture-Pane": location.hash.slice(1)}});
})();
</script>""" % json.dumps(seed)


def exercise_private_spaces(executable):
    with TemporaryDirectory(prefix="watra-private-") as temporary, serve_fixture(storage="account") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first, second = seed_session(directory, url)
        history = first.parent.parent / "history.sqlite3"

        def report(process, expected):
            actual = await_report(state["reports"], process)
            if actual != (expected, "|".join([expected] * 4).encode()):
                raise RuntimeError(f"Unexpected private Space storage: {actual!r}")

        def check_profile():
            for path in directory.glob("session-*.json"):
                raw = path.read_text()
                saved = json.loads(raw)
                if ("private-fixture-only" in raw or saved["active_space_id"] != first.name
                        or [s["id"] for s in saved["spaces"]] != [first.name, second]):
                    raise RuntimeError("Private activity escaped into a session snapshot")
            with closing(sqlite3.connect(history.as_uri() + "?mode=ro", uri=True)) as db:
                if db.execute("SELECT COUNT(*) FROM visits WHERE space_id LIKE 'private-%' OR url LIKE '%private-fixture-only%'").fetchone()[0]:
                    raise RuntimeError("Private activity escaped into history")
            if list(first.parent.glob("private-*")):
                raise RuntimeError("A private Space created a profile on disk")

        state["seed"] = "regular"
        for phase in ("normal", "forced", "recovered"):
            with run_app(executable, root, phase) as process:
                report(process, "regular")
                state["seed"] = None
                if phase != "recovered":
                    send_fixture_command(process, b"P")
                    report(process, "")
                    state["seed"] = "temporary"
                    send_fixture_command(process, b"R")
                    report(process, "temporary")
                    state["seed"] = None
                    send_fixture_command(process, b"R")
                    report(process, "temporary")
                    send_fixture_command(process, b"P")
                    report(process, "")
                    time.sleep(2)
                if phase != "forced":
                    send_fixture_command(process, b"X")
                    if process.wait(timeout=20):
                        raise RuntimeError("Normal exit failed")
            check_profile()
        print("Private Spaces isolated site data and left regular sessions intact after quit and forced stop", flush=True)


def check_account_reports(state, process, account, panes):
    expected = (account, "|".join([account] * 4).encode())
    remaining = set(panes)
    while remaining:
        pane, actual = await_report(state["reports"], process)
        if pane not in remaining or actual != expected:
            raise RuntimeError(f"Unexpected pane or account data for {account}: {pane!r}, {actual!r}")
        remaining.remove(pane)


def exercise_split_accounts(executable):
    with TemporaryDirectory(prefix="watra-accounts-") as temporary, serve_fixture(storage="account") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first, work = seed_session(directory, url + "#left")
        state["identify_panes"] = True
        for space, account, pane in ((first.name, "personal", "left"), (work, "work", "work")):
            select_space(directory, space, first_url=url + "#" + pane)
            state.update(seed=account, reports=Queue())
            with run_app(executable, root, "seed-" + account) as process:
                check_account_reports(state, process, account, [pane])
                time.sleep(8)

        latest = max(directory.glob("session-*.json"))
        session = json.loads(latest.read_text())
        personal = next(space for space in session["spaces"] if space["id"] == first.name)
        right = session["next_tab_id"]
        personal["tabs"].append(dict(id=str(uuid4()), runtime_id=right, title="Right", url=url + "#right"))
        personal["split_view"] = dict(left=personal["active_tab_id"], right=right, left_share=60)
        session["next_tab_id"] += 1
        session["active_space_id"] = first.name
        write_snapshot(directory, int(latest.stem.removeprefix("session-")) + 1, session)

        # Never reseed on recovery. A missing cookie or offline record must fail the check.
        state.update(seed=None, reports=Queue())
        with run_app(executable, root, "personal-split") as process:
            check_account_reports(state, process, "personal", ["left", "right"])

        # Stop only the single renderer in the active work Space.
        select_space(directory, work)
        log = directory / "Logs/watra.log"
        arguments = ("--disable-features=SpareRendererForSitePerProcess",)
        state["reports"] = Queue()
        with run_app(executable, root, "work-crash", arguments=arguments) as process:
            check_account_reports(state, process, "work", ["work"])
            offset = log.stat().st_size
            os.kill(only_renderer_child(process), signal.SIGKILL)
            await_log_event(log, "tab.renderer.stopped id=2", process, offset=offset)
            if process.poll() is not None:
                raise RuntimeError("Watra exited after its work renderer stopped")

        state["reports"] = Queue()
        with run_app(executable, root, "work-restart") as process:
            check_account_reports(state, process, "work", ["work"])
        select_space(directory, first.name)
        state["reports"] = Queue()
        with run_app(executable, root, "personal-restart") as process:
            check_account_reports(state, process, "personal", ["left", "right"])
        print("Both accounts and both personal panes recovered after the work renderer stopped", flush=True)


def exercise_site_data(executable):
    with TemporaryDirectory(prefix="watra-data-") as temporary, serve_fixture(storage="account") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first, second = seed_session(directory, url)
        log = directory / "Logs/watra.log"

        def check(phase, space, expected, *, seed=None, command=None, address=url):
            select_space(directory, space, first_url=address)
            state["seed"] = seed
            state["reports"] = Queue()
            with run_app(executable, root, phase) as process:
                actual = await_report(state["reports"], process)
                if actual != (expected, "|".join([expected] * 4).encode()):
                    raise RuntimeError(f"{phase}: unexpected cookie, local storage or file {actual!r}")
                if seed:
                    time.sleep(8)
                if command == b"C":
                    offset = log.stat().st_size
                    send_fixture_command(process, b"S")
                    await_log_event(log, "fixture.sites offline=2 cookies=2", process, offset=offset)
                if command:
                    offset = log.stat().st_size
                    send_fixture_command(process, command)
                    if command == b"Q":
                        if process.wait(timeout=20) or "space.clear.complete" not in log.read_text()[offset:]:
                            raise RuntimeError("Scheduled Space reset failed")
                    else:
                        await_log_event(log, "site.data.cleared", process, offset=offset)

        other_site = url.replace("127.0.0.1", "localhost")
        check("other-site", first.name, "other", seed="other", address=other_site)
        check("personal", first.name, "personal", seed="personal")
        check("work", second, "work", seed="work")
        check("clear-site", first.name, "personal", command=b"C")
        check("site-empty", first.name, "")
        check("work-after-site", second, "work")
        check("other-site-preserved", first.name, "other", address=other_site)
        check("restore-personal", first.name, "personal", seed="personal")
        check("clear-space", first.name, "personal", command=b"Q")
        check("space-empty", first.name, "")
        check("other-site-empty", first.name, "", address=other_site)
        check("work-after-space", second, "work")
        print("Site and Space clearing removed only the selected account's cookies, local storage, OPFS, Cache Storage and IndexedDB", flush=True)


def exercise_site_storage(executable, storage, expected_report):
    with (
        TemporaryDirectory(prefix=f"watra-{storage}-") as temporary,
        serve_fixture(storage=storage) as (url, state),
    ):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first_cache, second_space = seed_session(directory, url)
        first_space = first_cache.name
        phases = [
            ("seed-first-space", first_space, "first", None, "first"),
            ("seed-second-space", second_space, "second", None, "second"),
            ("restore-first-space", first_space, None, "first", "first"),
            ("restore-second-space", second_space, None, "second", "second"),
        ]
        if storage == "http-cache":
            phases.extend([
                ("clear-cache", first_space, None, "first", "first"),
                ("fresh-cache", first_space, "refetched", None, "refetched"),
                ("intact-cache", second_space, None, "second", "second"),
            ])
        if storage == "opfs":
            phases.extend([
                ("interrupt-first-write", first_space, "interrupt", "first", "first|pending"),
                ("recover-first-file", first_space, None, "first", "first"),
                ("check-second-after-interruption", second_space, None, "second", "second"),
                ("rewrite-after-interruption", first_space, "updated", "first", "updated"),
                ("check-second-after-rewrite", second_space, None, "second", "second"),
                ("reload-during-write", first_space, "live-reload", "updated", "updated|pending"),
                ("verify-reloaded-file", first_space, None, "live-recovered", "live-recovered"),
                ("check-second-after-reload", second_space, None, "second", "second"),
                ("delete-first-file", first_space, "delete", "live-recovered", "missing"),
                ("verify-second-file", second_space, None, "second", "second"),
                ("verify-first-file-absent", first_space, None, "missing", "missing"),
            ])
        for phase, space, seed, before, after in phases:
            select_space(directory, space)
            state["seed"] = seed
            state["reports"] = Queue()
            with run_app(executable, root, phase) as process:
                report = await_report(state["reports"], process)
                expected = expected_report(before, after).encode()
                if report != expected:
                    raise RuntimeError(
                        f"Unexpected {storage} values during {phase}: {report!r}, expected {expected!r}"
                    )
                if phase == "clear-cache":
                    log = directory / "Logs/watra.log"
                    offset = log.stat().st_size
                    send_fixture_command(process, b"H")
                    await_log_event(log, "site.data.cleared", process, offset=offset)
                if storage == "opfs" and seed == "live-reload":
                    recovered = await_report(state["reports"], process)
                    if recovered != b"updated|live-recovered":
                        raise RuntimeError(f"Unexpected OPFS values after reload: {recovered!r}")
        print(f"Both spaces restored their own {storage} data for the same origin", flush=True)


def exercise_split_view(executable):
    with TemporaryDirectory(prefix="watra-split-recovery-") as temporary, serve_fixture(storage="split-view") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        profile, second_space = seed_session(directory, url + "seed")
        with run_app(executable, root, "seed") as process:
            if await_report(state["reports"], process)[0][0] != "/seed":
                raise RuntimeError("The split fixture did not seed its first Space")
            time.sleep(2)
        if "watra_persistent" not in read_cookie_names(profile):
            raise RuntimeError("The split fixture's cookie did not reach disk")

        latest = max(directory.glob("session-*.json"))
        generation = int(latest.stem.removeprefix("session-"))
        session = json.loads(latest.read_text())
        first, second = session["spaces"]
        first["tabs"][0]["url"] = url + "left"
        first["tabs"].append(dict(id=str(uuid4()), runtime_id=3, title="Right", url=url + "right"))
        first["split_view"] = dict(left=1, right=3, left_share=60)
        second["tabs"][0]["url"] = url + "other"
        session["next_tab_id"] = 4
        write_snapshot(directory, generation + 1, session)

        expected = {"/left": [120, 640], "/right": [40, 1930]}
        state["positions"] = expected
        for phase in ("split", "split-restarted"):
            with run_app(executable, root, phase) as process:
                readings = {}
                for _ in range(2):
                    (path, x, y), cookie = await_report(state["reports"], process)
                    if cookie != "watra_persistent=split":
                        raise RuntimeError(f"{path} loaded without its Space's cookie")
                    readings[path] = [x, y]
                if readings != expected:
                    raise RuntimeError(f"{phase}: expected {expected}, got {readings}")

                deadline = time.monotonic() + 6
                while time.monotonic() < deadline and process.poll() is None:
                    restored = json.loads(max(directory.glob("session-*.json")).read_text())
                    saved_space = restored["spaces"][0]
                    positions = {
                        tab["url"].removeprefix(url.rstrip("/")): [scroll["x"], scroll["y"]]
                        for tab in saved_space["tabs"]
                        if (scroll := tab.get("scroll_position")) is not None
                    }
                    if saved_space.get("split_view") == first["split_view"] and positions == expected:
                        break
                    time.sleep(0.05)
                else:
                    raise RuntimeError(f"{phase}: split pair or pane positions missing from session: {positions}")
            state["positions"] = {}

        select_space(directory, second_space)
        with run_app(executable, root, "other-space") as process:
            if await_report(state["reports"], process) != (["/other", 0, 0], ""):
                raise RuntimeError("The other Space received a pane, scroll position or cookie from Split View")
        print("Both split panes restored their own scroll positions and kept their Space's cookie isolated", flush=True)


def exercise_tab_scroll(executable):
    with TemporaryDirectory(prefix="watra-tab-scroll-") as temporary, serve_fixture(storage="tab-scroll") as (url, state):
        root = Path(temporary).resolve()
        directory = root / "Development"
        first_cache, second_space = seed_session(directory, url)
        first_space = first_cache.name
        initial = json.loads(max(directory.glob("session-*.json")).read_text())
        initial["spaces"][0]["tabs"].append(
            {"id": str(uuid4()), "runtime_id": 3, "title": "Sibling", "url": url}
        )
        initial["next_tab_id"] = 4
        write_snapshot(directory, 2, initial)

        def verify(phase, space, tab_id, seed, expected, path="/", *, checkpoint=False):
            select_space(directory, space, tab_id)
            state["seed"] = seed
            state["reports"] = Queue()
            with run_app(executable, root, phase) as process:
                report = json.loads(await_report(state["reports"], process))
                if report != [path, *expected]:
                    raise RuntimeError(f"{phase}: expected {path} at {expected}, got {report}")
                if checkpoint:
                    position = dict(zip(("x", "y"), expected)) if any(expected) else None
                    deadline = time.monotonic() + 6
                    while time.monotonic() < deadline and process.poll() is None:
                        snapshot = json.loads(max(directory.glob("session-*.json")).read_text())
                        tabs = next(saved["tabs"] for saved in snapshot["spaces"] if saved["id"] == space)
                        tab = next(saved for saved in tabs if saved["runtime_id"] == tab_id)
                        if tab["url"] == url.rstrip("/") + path and tab.get("scroll_position") == position:
                            return
                        time.sleep(0.05)
                    raise RuntimeError(f"{phase}: the tab's position did not reach its session snapshot")

        verify("scroll-first", first_space, 1, [150, 960], [150, 960], checkpoint=True)
        state["layout_delay"] = 900
        verify("unvisited-sibling", first_space, 3, None, [0, 0])
        state["layout_delay"] = 0
        verify("scroll-sibling", first_space, 3, [0, 2400], [0, 2400], checkpoint=True)
        verify("unvisited-second-space", second_space, 2, None, [0, 0])
        verify("scroll-second-space", second_space, 2, [300, 1760], [300, 1760], checkpoint=True)
        verify("restore-first", first_space, 1, None, [150, 960])
        verify("restore-sibling", first_space, 3, None, [0, 2400])
        verify("restore-second-space", second_space, 2, None, [300, 1760])
        state["layout_delay"] = 1700
        state["report_before_layout"] = True
        verify("interrupt-before-layout", second_space, 2, None, [0, 0])
        state["layout_delay"] = 900
        state["report_before_layout"] = False
        verify("restore-after-layout", second_space, 2, None, [300, 1760], checkpoint=True)
        state["layout_delay"] = 0
        verify("return-first-to-top", first_space, 1, [0, 0], [0, 0], checkpoint=True)
        verify("restore-first-at-top", first_space, 1, None, [0, 0])
        state["redirect"] = True
        verify("redirect-second", second_space, 2, None, [0, 0], "/redirected", checkpoint=True)
        print("Tabs restored distinct scroll positions at the same URL, even when interrupted during delayed layout", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path, help="debug Watra .app built by script/build_and_run.sh --build-fixture")
    parser.add_argument("--delay", type=float, action="append", help="seconds after the page sets cookies (default: 2, 8, and 20)")
    parser.add_argument("--cookies-only", action="store_true", help="record localStorage recovery without requiring it")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--all", action="store_true", help="run cookie recovery and all checks except --live-opfs")
    mode.add_argument(
        "--live-opfs", dest="check", action="store_const", const=exercise_live_opfs,
        help="switch Spaces during an OPFS write (excluded from --all)",
    )
    checks = [
        ("--invalid-snapshots", "check rejection and repair of a damaged development session", exercise_invalid_snapshots),
        ("--duplicate-tab", "check recovery from equivalent tab UUIDs across Spaces", exercise_duplicate_tab),
        ("--storage-retry", "check recovery from an unavailable Space cache", exercise_storage_retry),
        ("--temporary-profile", "check in-memory fallback when the profile is unavailable", exercise_temporary_profile),
        ("--profile-lock", "check exclusive profile ownership across Watra instances", exercise_profile_lock),
        ("--profile-files", "check that linked profile files are rejected", exercise_profile_files),
        ("--zoom", "verify page zoom isolation and reset", exercise_zoom),
        ("--popup", "check popup cookie recovery and opener history isolation", exercise_popup),
        ("--navigation", "check the early checkpoint for a page with resources still loading", exercise_navigation),
        ("--checkpoint-retry", "check recovery after a failed automatic save", exercise_checkpoint_retry),
        ("--history-titles", "check that reloading a URL keeps both history titles", exercise_history_titles),
        ("--renderer-crash", "check recovery after stopping the selected page renderer", exercise_renderer_crash),
        ("--private-spaces", "verify private isolation on normal exit and forced restart", exercise_private_spaces),
        ("--split-accounts", "check two accounts and Split View after a renderer crash", exercise_split_accounts),
        ("--site-data", "verify clearing site and Space data with two accounts", exercise_site_data),
        ("--split-opfs", "check exclusive OPFS writes across split panes", exercise_split_opfs),
        ("--split-view", "check Split View restores both panes within their original Space", exercise_split_view),
        ("--tab-scroll", "check tab scroll recovery and isolation across two spaces", exercise_tab_scroll),
        (
            "--http-cache", "check HTTP cache recovery and isolation across two spaces",
            lambda executable: exercise_site_storage(
                executable, "http-cache", lambda _before, after: after,
            ),
        ),
        (
            "--opfs", "check OPFS recovery and isolation across two spaces",
            lambda executable: exercise_site_storage(
                executable, "opfs", lambda before, after: f"{before or 'missing'}|{after}",
            ),
        ),
        (
            "--indexed-db", "check IndexedDB recovery and isolation across two spaces",
            lambda executable: exercise_site_storage(
                executable, "indexed-db", lambda before, after: f"{before or ''}|{after}",
            ),
        ),
        (
            "--service-worker", "check service worker and Cache Storage recovery across two spaces",
            lambda executable: exercise_site_storage(
                executable, "service-worker", expected_service_worker_report,
            ),
        ),
    ]
    for flag, help_text, check in checks:
        mode.add_argument(flag, dest="check", action="store_const", const=check, help=help_text)

    args = parser.parse_args()
    executable = args.bundle.resolve() / "Contents/MacOS/watra-desktop"
    if not executable.is_file():
        parser.error(f"Watra executable not found: {executable}")
    with executable.open("rb") as binary, mmap(binary.fileno(), 0, access=ACCESS_READ) as contents:
        if contents.find(b"WATRA_DEV_PROFILE_DIR must be an absolute path") < 0:
            parser.error("The bundle does not support isolated development profiles. Rebuild the debug bundle.")
        if any(contents.find(marker) < 0 for marker in (
            b"Cannot prohibit fixture activation before GPUI launch",
            b"Background fixture lost isolation from the desktop",
        )):
            parser.error("The bundle lacks background fixture support. Rebuild the debug bundle.")
    plist = executable.parents[1] / "Info.plist"
    if not plist.is_file() or plistlib.loads(plist.read_bytes()).get("LSBackgroundOnly") is not True:
        parser.error("Use the background-only test bundle built with --build-fixture.")
    if args.check is not None:
        args.check(executable)
        return
    if args.delay is not None and any(not 0 < delay <= 60 for delay in args.delay):
        parser.error("--delay must be greater than zero and no more than 60 seconds")
    if args.delay is None:
        exercise(executable, 2, require_local_storage=False)
    for delay in args.delay or (8, 20):
        exercise(executable, delay, require_local_storage=not args.cookies_only)
    if args.all:
        for _, _, check in checks:
            check(executable)


if __name__ == "__main__":
    main()
