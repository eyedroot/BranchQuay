"""Exercise the macOS trust probe and live renewal without changing the keychain."""

import http.client
import json
import os
import socket
import ssl
import tempfile
from pathlib import Path

from desktop import check_ports, site_address, wait_until
from rune_live import Desktop, PORT, api
from rune_workspace import key


def leaf(host, port, ca):
    context = ssl.create_default_context(cafile=ca)
    with socket.create_connection(("127.0.0.1", port), timeout=5) as conn:
        with context.wrap_socket(conn, server_hostname=host) as stream:
            return stream.getpeercert(binary_form=True)


def private_actions():
    for action in ("check", "trust", "remove", "renew"):
        conn = http.client.HTTPConnection("127.0.0.1", PORT, timeout=5)
        try:
            conn.request("POST", f"/api/certificate/{action}", "{}", {"X-BranchQuay": "1"})
            response = conn.getresponse()
            assert response.status >= 400 and "error" in json.loads(response.read())
        finally:
            conn.close()


def exercise(app, home):
    app.call("hello")
    folder = home.parent / "sample"
    folder.mkdir()
    (folder / "index.html").write_text("sample")
    api("add", {"path": str(folder), "depth": 0})
    (site,) = api("state")["projects"]
    url = site_address(site, PORT)
    host, port = url.hostname, url.port or 443
    ca = home / "ca.pem"
    certificate = ca.read_bytes()
    initial = leaf(host, port, ca)
    private_actions()
    assert leaf(host, port, ca) == initial
    app.tap("nav-settings")
    app.tap("settings-status")
    app.expect("certificate-trust")
    assert not app.has("certificate-remove")
    assert app.has("certificate-expiry")
    app.tap("certificate-trust")
    app.expect("certificate-confirm")
    assert "SHA-256" in str(app.elements())
    app.tap("certificate-cancel")
    app.tap("certificate-trust")
    key(app, "Escape")
    assert app.has("certificate-trust") and not app.has("certificate-confirm")
    app.tap("certificate-renew")
    app.tap("settings-runtime")
    app.tap("settings-status")
    app.expect("certificate-trust")
    assert not app.has("certificate-confirm")
    assert leaf(host, port, ca) == initial
    app.tap("certificate-renew")
    app.tap("certificate-confirm")
    app.expect("certificate-trust")
    assert not app.has("certificate-error")
    renewed = leaf(host, port, ca)
    assert renewed != initial and ca.read_bytes() == certificate
    api("scan", {})
    assert leaf(host, port, ca) == renewed
    os.chmod(home / "ca.key", 0o640)
    app.tap("certificate-check")
    app.expect("certificate-renew")
    assert not app.has("certificate-trust")
    os.chmod(home / "ca.key", 0o600)
    app.tap("certificate-check")
    app.expect("certificate-trust")
    assert "ca_der" not in api("state")
    print("Native trust checks, cancellation, profile permissions, active SAN renewal and API isolation passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        home = Path(folder).resolve() / "profile"
        app = Desktop(home)
        try:
            exercise(app, home)
        finally:
            app.close()
        check_ports(PORT)
