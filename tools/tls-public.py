#!/usr/bin/env python3
"""Opt-in public-network check; never part of deterministic make check."""
import sys

from smoke import Minik, ROOT, contains, free_pages


def main():
    guest = Minik(capture="tls-public.pcap")
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        raw = guest.command("curl -i https://google.com/")
        contains(raw, "HTTP/1.1 200 OK")
        contains(raw.lower(), "<html")
        assert "sh: exit status" not in raw, raw
        assert "TEST TRUST" not in raw, raw
        rendered = guest.command("browse https://google.com/")
        contains(rendered, "HTTP 200 | https://www.google.com/")
        contains(rendered, "Google")
        assert "sh: exit status" not in rendered, rendered
        assert free_pages(guest.command("mem")) == baseline, "public TLS pages leaked"
        guest.halt()
        print(f"PASS: actual Google via guest curl ({len(raw)} displayed characters, headers included) "
              "and browse; verified public trust, HTTPS redirect and page reclamation")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-12000:])
        raise
    finally:
        (ROOT / "build/tls-public.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
