#!/usr/bin/env python3
"""Publish README.md as UniFork's Docker Hub repository description."""

from __future__ import annotations

import argparse
import json
import os
import re
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
README = "README.md"
API = "https://hub.docker.com/v2"
# Docker Hub's limits, in bytes.
FULL_LIMIT = 25_000
SHORT_LIMIT = 100
IMAGES = (".png", ".svg", ".jpg", ".jpeg", ".gif", ".webp")
# The target of a markdown link or image, and the value of an HTML src or href.
TARGET = re.compile(r'(?P<left>\]\(|\b(?:src|href)=")(?P<url>[^)"\s]+)')
SCHEME = re.compile(r"[a-z][a-z0-9+.-]*:", re.IGNORECASE)


def absolute(url: str, repository: str, ref: str) -> str:
    """Where a README target points from outside the repository, at ref."""
    if SCHEME.match(url) or url.startswith("//"):
        return url
    if url.startswith("#"):
        return f"https://github.com/{repository}/blob/{ref}/{README}{url}"
    path = url.removeprefix("./")
    if path.split("#")[0].lower().endswith(IMAGES):
        return f"https://raw.githubusercontent.com/{repository}/{ref}/{path}"
    return f"https://github.com/{repository}/blob/{ref}/{path}"


def render(readme: str, repository: str, ref: str) -> str:
    """The README with every relative target made absolute at ref."""
    full = TARGET.sub(lambda m: m["left"] + absolute(m["url"], repository, ref), readme)
    size = len(full.encode("utf-8"))
    if size > FULL_LIMIT:
        raise ValueError(f"The README is {size} bytes; Docker Hub takes at most {FULL_LIMIT}")
    return full


def call(method: str, url: str, body: dict, token: str | None = None) -> dict:
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(url, json.dumps(body).encode(), headers, method=method)
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)


def publish(repository: str, ref: str, description: str) -> None:
    if len(description.encode("utf-8")) > SHORT_LIMIT:
        raise ValueError(f"The short description is longer than {SHORT_LIMIT} bytes")
    full = render((ROOT / README).read_text(encoding="utf-8"), repository, ref)
    login = {"identifier": os.environ["DOCKERHUB_USERNAME"], "secret": os.environ["DOCKERHUB_TOKEN"]}
    token = call("POST", f"{API}/auth/token", login)["access_token"]
    hub = f"{os.environ['DOCKERHUB_USERNAME']}/unifork"
    body = {"full_description": full, "description": description}
    saved = call("PATCH", f"{API}/repositories/{hub}/", body, token)
    if saved.get("full_description") != full:
        raise RuntimeError("Docker Hub did not keep the description it was sent")
    print(f"Docker Hub description of {hub} is the README at {ref}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("render", "publish"))
    parser.add_argument("--repository", required=True, help="GitHub repository, owner/name")
    parser.add_argument("--ref", required=True, help="Tag or branch the links point at")
    parser.add_argument("--description", default="", help="Docker Hub short description")
    args = parser.parse_args()
    if args.command == "render":
        print(render((ROOT / README).read_text(encoding="utf-8"), args.repository, args.ref), end="")
    else:
        publish(args.repository, args.ref, args.description)


if __name__ == "__main__":
    main()
