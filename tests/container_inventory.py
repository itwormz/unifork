"""Exercise the release container against a local HTTPS UniFi fixture."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import ssl
import subprocess
import sys
import tempfile
from threading import Thread


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("X-API-Key") != "fixture-token":
            self.send_error(401)
            return
        if self.path == "/proxy/network/v2/api/site/default/trafficroutes":
            payload = [{"enabled": True}, {"enabled": False}]
        elif self.path == "/proxy/network/api/s/default/rest/networkconf":
            payload = {"data": [
                {"purpose": "wan"},
                {"purpose": "vpn-client", "private_key": "must-not-be-printed"},
            ]}
        else:
            self.send_error(404)
            return
        body = json.dumps(payload).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main(images):
    with tempfile.TemporaryDirectory() as work:
        directory = Path(work)
        ca, ca_key, cert, key, csr, ext = [
            directory / name
            for name in ("ca.pem", "ca.key", "cert.pem", "key.pem", "server.csr", "server.ext")
        ]
        ext.write_text("subjectAltName=IP:127.0.0.1\nbasicConstraints=critical,CA:FALSE\n")
        commands = [
            ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
             "-subj", "/CN=UniFi test CA", "-keyout", str(ca_key), "-out", str(ca)],
            ["req", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=127.0.0.1",
             "-keyout", str(key), "-out", str(csr)],
            ["x509", "-req", "-in", str(csr), "-CA", str(ca), "-CAkey", str(ca_key),
             "-CAcreateserial", "-days", "1", "-extfile", str(ext), "-out", str(cert)],
        ]
        for command in commands:
            subprocess.run(["openssl", *command], check=True, capture_output=True)
        ca.chmod(0o644)
        with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
            tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            tls.load_cert_chain(cert, key)
            server.socket = tls.wrap_socket(server.socket, server_side=True)
            thread = Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                for image in images:
                    result = subprocess.run(
                        ["docker", "run", "--rm", "--network=host", "--read-only",
                         "--cap-drop=ALL", "--security-opt=no-new-privileges",
                         "--mount", f"type=bind,src={ca},dst=/fixture.pem,readonly",
                         "-e", f"UNIFORK_CONTROLLER_URL=https://127.0.0.1:{server.server_port}",
                         "-e", "UNIFORK_SITE=default", "-e", "UNIFORK_CONTROLLER_API_KEY=fixture-token",
                         "-e", "UNIFORK_CONTROLLER_CA_FILE=/fixture.pem", image, "check"],
                        check=True, capture_output=True, text=True,
                    )
                    expected = "PBR: 2 (1 enabled); WAN: 1; VPN clients: 1"
                    if result.stdout.strip() != expected or result.stderr:
                        raise AssertionError(f"Unexpected inventory output for {image}")
                    print(f"{image}: HTTPS, token and inventory passed")
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    if len(sys.argv) < 2:
        raise SystemExit("Pass at least one built image tag.")
    main(sys.argv[1:])
