#!/usr/bin/env python3
"""Opt-in original public response capture; never rewrites website bytes."""
import argparse
import hashlib
import json
import subprocess
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin


class Resources(HTMLParser):
    def __init__(self):
        super().__init__()
        self.resources = []

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "link" and "stylesheet" in attrs.get("rel", "").lower().split():
            self.resources.append(("css", attrs.get("href", "")))
        elif tag == "script" and attrs.get("src"):
            self.resources.append(("js", attrs["src"]))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    records = []

    def capture(url, name):
        body = args.output / name
        headers = args.output / (name + ".headers")
        result = subprocess.run([
            "curl", "-4", "--noproxy", "*", "-sS", "-L", "--http1.1",
            "--tlsv1.2", "--tls-max", "1.2", "--max-time", "45",
            "--max-filesize", str(8 * 1024 * 1024),
            "-A", "Minik/0.1", "-H", "Accept-Encoding: identity",
            "-D", str(headers), "-o", str(body),
            "-w", "%{http_code}\t%{url_effective}\t%{content_type}", url,
        ], capture_output=True, text=True, timeout=55)
        if result.returncode:
            raise RuntimeError(f"{url}: curl {result.returncode}: {result.stderr}")
        status, final, mime = result.stdout.split("\t")
        record = dict(url=url, final_url=final, status=int(status), content_type=mime,
                      file=name, bytes=body.stat().st_size,
                      sha256=hashlib.sha256(body.read_bytes()).hexdigest())
        records.append(record)
        (args.output / "manifest.json").write_text(
            json.dumps(dict(client="Minik/0.1; direct IPv4 TLS1.2 HTTP1.1; identity encoding",
                            records=records), indent=2) + "\n")
        return record

    page = capture("https://www.apple.com/", "page.html")
    if page["status"] != 200:
        raise RuntimeError(f"Apple returned HTTP {page['status']}; response preserved")
    resources = Resources()
    resources.feed((args.output / "page.html").read_text())
    for index, (kind, relative) in enumerate(resources.resources):
        if relative:
            capture(urljoin(page["final_url"], relative), f"{index:02d}.{kind}")
    print(json.dumps(records, indent=2))


if __name__ == "__main__":
    main()
