"""Check the deployed form-login flow. Provide the test admin password on stdin."""

import http.cookiejar
import json
import re
import sys
import urllib.error
import urllib.parse
import urllib.request


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, request, fp, code, message, headers, new_url):
        return None


def main():
    base = sys.argv[1]
    password = sys.stdin.readline().rstrip("\r\n")
    cookies = http.cookiejar.CookieJar()
    opener = urllib.request.build_opener(
        urllib.request.ProxyHandler({}), NoRedirect(), urllib.request.HTTPCookieProcessor(cookies)
    )

    def request(path, fields=None):
        data = urllib.parse.urlencode(fields).encode() if fields is not None else None
        try:
            response = opener.open(urllib.request.Request(base + path, data=data), timeout=15)
        except urllib.error.HTTPError as error:
            response = error
        with response:
            return response.status, response.headers, response.read().decode()

    def check_brand(page):
        assert "<title>UniFork · " in page and 'alt="UniFork"' in page
        assets = {
            "logo.svg": ("image/svg+xml", b"<svg"),
            "favicon.svg": ("image/svg+xml", b"<svg"),
            "favicon.ico": ("image/vnd.microsoft.icon", b"\x00\x00\x01\x00"),
            "favicon-16x16.png": ("image/png", b"\x89PNG"),
            "favicon-32x32.png": ("image/png", b"\x89PNG"),
            "apple-touch-icon.png": ("image/png", b"\x89PNG"),
        }
        for name, (content_type, signature) in assets.items():
            path = next(
                path for path in re.findall(r'(?:href|src)="([^"]+)"', page)
                if path.rsplit("/", 1)[-1] == name
            )
            with opener.open(urllib.parse.urljoin(base + "/", path), timeout=15) as response:
                assert response.status == 200 and response.headers.get_content_type() == content_type
                assert response.read(len(signature)) == signature

    status, headers, _ = request("/")
    assert status == 303 and headers["Location"] == "/login" and not headers["WWW-Authenticate"]
    assert request("/api/connection")[0] == 401
    assert request("/api/vpn/status")[0] == 401
    status, _, page = request("/login")
    assert status == 200 and '<form action="/login"' in page
    check_brand(page)
    assert request("/login", {"user": "admin", "password": "intentionally-wrong"})[0] == 401
    status, headers, _ = request("/login", {"user": "admin", "password": password})
    assert status == 303 and "HttpOnly" in headers["Set-Cookie"]
    status, _, page = request("/")
    assert status == 200, f"Map returned HTTP {status}"
    check_brand(page)
    data = json.loads(re.search(r'<script type="application/json" id="data">(.*?)</script>', page).group(1))
    assert data["routes"] and data["outputs"]
    status, headers, body = request("/api/connection")
    assert status == 200 and headers["Cache-Control"] == "no-store"
    assert json.loads(body) == {"connected": True}
    status, _, body = request("/api/vpn/status")
    assert status == 200 and set(json.loads(body).values()) <= {"connected", "connecting", "disconnected", "unknown"}
    assert request("/logout", {})[0] == 303 and request("/")[0] == 303
    print(f"Form login, cookie, live map ({len(data['routes'])} PBR, "
          f"{len(data['outputs'])} outputs), branding, and logout passed.")


if __name__ == "__main__":
    main()
