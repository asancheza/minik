#!/usr/bin/env python3
"""Actual guest HTTPS + bounded adaptive TS video, private additive test CA only."""
import argparse
import functools
import http.server
import json
import os
from pathlib import Path
import shutil
import ssl
import subprocess
import threading
import time
from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send
from tls import certificates, FIXTURES

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args):
        pass
    def do_GET(self):
        server = self.server
        server.requests.append(self.path)
        if self.path == "/start":
            self.send_response(302)
            self.send_header("Location","/hls/master.m3u8")
            self.send_header("Content-Length","0")
            self.end_headers()
            return
        if self.path == "/hls/master.m3u8":
            low = (ROOT/"build/media-fixtures/low.ts").stat().st_size*8
            high = (ROOT/"build/media-fixtures/high.ts").stat().st_size*8
            data = (f"#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-STREAM-INF:BANDWIDTH={low}\nlow/list.m3u8\n"
                    f"#EXT-X-STREAM-INF:BANDWIDTH={high}\nhigh/list.m3u8\n").encode()
        elif self.path in ("/hls/low/list.m3u8","/hls/high/list.m3u8"):
            data = b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:1,\n0.ts\n#EXTINF:1,\n1.ts\n#EXTINF:1,\n2.ts\n#EXT-X-ENDLIST\n"
        elif self.path.startswith("/hls/low/") and self.path.endswith(".ts"):
            data = (ROOT/"build/media-fixtures/low.ts").read_bytes()
        elif self.path.startswith("/hls/high/") and self.path.endswith(".ts"):
            data = (ROOT/"build/media-fixtures/high.ts").read_bytes()
        elif self.path == "/clip.mpg":
            data = (ROOT/"build/media-fixtures/clip.mpg").read_bytes()
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length",str(len(data)))
        self.send_header("Connection","close")
        self.end_headers()
        for at in range(0,len(data),4096):
            if self.path.endswith(".ts"):
                time.sleep(server.delay)
            self.wfile.write(data[at:at+4096])
            self.wfile.flush()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso",type=Path,required=True)
    parser.add_argument("--cpus",type=int,choices=(2,4),default=2)
    parser.add_argument("--evidence",type=Path)
    args = parser.parse_args()
    root = args.evidence or ROOT/f"build/media-https-{args.cpus}"
    root.mkdir(parents=True,exist_ok=True)
    if (root/"media.img").exists():
        raise RuntimeError("refusing to overwrite existing private evidence disk")
    certificates()
    for name in ("ca.pem","valid.pem","valid.key","expired.pem","expired.key"):
        shutil.copyfile(FIXTURES/name,root/name)
    env = dict(os.environ, MINIK_TLS_TEST_CA=str(root/"ca.pem"),
        CARGO_TARGET_DIR="target/media-tls", CARGO_BUILD_JOBS="2",
        CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes")
    subprocess.run(["cargo","build","--offline","--release","--target","x86_64-unknown-none",
                    "-p","minik-apps","--bin","mediaprobe"],env=env,check=True)
    binary = root/"mediaprobe"
    subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",
                    ROOT/"target/media-tls/x86_64-unknown-none/release/mediaprobe",binary],check=True)
    iso,blank,disk = root/"media.iso",root/"blank.img",root/"media.img"
    shutil.copyfile(args.iso,iso)
    provision(blank)
    guest = Minik(iso=iso,disk=blank,network=False,cpus=args.cpus)
    try:
        guest.until("minik> ",timeout=90)
        guest.halt()
    finally:
        guest.close()
    upgrade(blank,disk,additions=[f"/data/mediaprobe={binary}",
                                 f"/data/PL-MPEG-NOTICE={ROOT/'apps/media/NOTICE'}"])
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    context.maximum_version = ssl.TLSVersion.TLSv1_2
    context.load_cert_chain(root/"valid.pem",root/"valid.key")
    server = http.server.ThreadingHTTPServer(("0.0.0.0",0),Handler)
    server.socket = context.wrap_socket(server.socket,server_side=True)
    server.requests,server.delay = [],0.002
    worker = threading.Thread(target=server.serve_forever,daemon=True)
    worker.start()
    guest = Minik(iso=iso,disk=disk,cpus=args.cpus,qmp=root/"qmp.sock",
                  capture=str(root.relative_to(ROOT/"build")/"network.pcap"))
    monitor = None
    reports = []
    try:
        guest.until("minik> ",timeout=90)
        baseline = free_pages(guest.command("mem"))
        monitor = Monitor(root/"qmp.sock")
        base = f"https://10.0.2.2:{server.server_port}"
        send(guest,f"/data/mediaprobe {base}/clip.mpg")
        guest.until("media: ready",timeout=90)
        time.sleep(0.15)
        first = screenshot(monitor,root/"https-first.ppm")
        time.sleep(0.5)
        second = screenshot(monitor,root/"https-second.ppm")
        assert first != second
        guest.until("media: ended",timeout=30)
        guest.until("minik> ",timeout=30)
        assert free_pages(guest.command("mem")) == baseline
        for mode,delay in (("fast",0.002),("slow",0.12)):
            server.delay = delay
            server.requests.clear()
            send(guest,f"/data/mediaprobe {base}/start --hls")
            ready = guest.until("media: ready",timeout=90)
            time.sleep(0.2)
            screenshot(monitor,root/f"{mode}-first.ppm")
            output = ready+guest.until("media: adaptive=",timeout=90)+guest.until("minik> ",timeout=30)
            assert "media HLS" not in output, output
            if mode == "fast":
                assert "dimensions=(320, 240)" in output,output
                assert any("/high/" in p and p.endswith(".ts") for p in server.requests),server.requests
            else:
                assert "dimensions=(320, 240)" not in output,output
                assert not any("/high/" in p and p.endswith(".ts") for p in server.requests),server.requests
            assert "/hls/master.m3u8" in server.requests
            assert free_pages(guest.command("mem")) == baseline
            reports.append({"mode":mode,"actual_chunk_delay_ms":delay*1000,
                            "requests":list(server.requests),"guest":output})
        # A genuine TLS hostname failure must never produce player-ready state.
        context.load_cert_chain(root/"expired.pem",root/"expired.key")
        output = guest.command(f"/data/mediaprobe {base}/clip.mpg",timeout=90)
        assert "media: ready" not in output and "TLS failed" in output,output
        assert free_pages(guest.command("mem")) == baseline
        (root/"proof.json").write_text(json.dumps({"cpus":args.cpus,
            "https_changing_frames":True,"hls_final_url_resolution":True,
            "measured_slow_fast_renditions":reports,"cleanup":True,
            "expired_certificate_rejected":True,"certificate_rejection":output,
            "audio":"unsupported"},indent=2))
        guest.halt()
    finally:
        if monitor:
            monitor.socket.close()
        (root/"guest.log").write_bytes(guest.transcript)
        guest.close()
        server.shutdown()
        server.server_close()
        worker.join()
    print(root/"proof.json")
if __name__ == "__main__":
    main()
