#!/usr/bin/env python3
"""HOST real mbedTLS/bridge TLS check. Explicitly no Native/VM/camera/TCC gate.

Requires existing mbedTLS sources (MBEDTLS_DIR, default /opt/mbedtls), cc, openssl.
Does not install/download dependencies, use containers or mutate trust stores.
Synthetic identities exist only inside an automatically removed test directory.
"""
import os
from pathlib import Path
import re
import socket
import ssl
import subprocess
import tempfile
import threading

ROOT = Path(__file__).resolve().parents[1]


def main():
    vendor = Path(os.environ.get("MBEDTLS_DIR", "/opt/mbedtls"))
    if not (vendor / "include/mbedtls/ssl.h").is_file() or not (vendor / "library/ssl_tls.c").is_file():
        raise SystemExit("BLOCKED: real mbedTLS source tree unavailable; set MBEDTLS_DIR. No shims/installation performed.")
    with tempfile.TemporaryDirectory(prefix="minik-camera-tls-") as directory:
        work = Path(directory)
        def openssl(*args):
            subprocess.run(["openssl", *args], cwd=work, check=True, stdout=subprocess.DEVNULL,
                           stderr=subprocess.PIPE)
        for name in ("default", "scoped"):
            openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                    "-nodes", "-keyout", f"{name}.key", "-out", f"{name}.pem", "-days", "1",
                    "-subj", f"/CN=Minik HOST synthetic {name} CA",
                    "-addext", "basicConstraints=critical,CA:TRUE",
                    "-addext", "keyUsage=critical,keyCertSign,cRLSign")
            openssl("x509", "-in", f"{name}.pem", "-outform", "DER", "-out", f"{name}.der")
        for name, authority, hostname in [
            ("server", "scoped", "minik-camera.local"),
            ("default-server", "default", "minik-default.local"),
        ]:
            openssl("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                    "-nodes", "-keyout", f"{name}.key", "-out", f"{name}.csr",
                    "-subj", f"/CN={hostname}")
            (work / f"{name}.ext").write_text(
                "basicConstraints=critical,CA:FALSE\n"
                "keyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n"
                f"subjectAltName=DNS:{hostname}\n")
            openssl("x509", "-req", "-in", f"{name}.csr", "-CA", f"{authority}.pem",
                    "-CAkey", f"{authority}.key", "-CAcreateserial", "-out", f"{name}.pem",
                    "-days", "1", "-extfile", f"{name}.ext")
        environment = dict(os.environ)
        environment.pop("MINIK_TLS_TEST_CA", None)
        subprocess.run(["python3", str(ROOT / "user/tls/roots.py"),
                        str(work / "default.pem"), str(work / "roots.h")],
                       env=environment, check=True)
        recipe = (ROOT / "user/tls/Makefile").read_text()
        names = re.search(r"SOURCES = (.*?)\nOBJECTS", recipe, re.S).group(1).replace("\\\n", " ").split()
        sources = [str(vendor / "library" / (name + ".c")) for name in names]
        subprocess.run([
            os.environ.get("CC", "cc"), "-std=c99", "-O1", "-Wall", "-Wextra", "-Werror",
            "-fno-builtin", "-D_DEFAULT_SOURCE", '-DMBEDTLS_CONFIG_FILE="config.h"',
            "-I" + str(ROOT / "user/tls"), "-I" + str(work),
            "-I" + str(vendor / "include"), "-I" + str(vendor / "library"),
            str(ROOT / "tools/camera-tls-host.c"), str(ROOT / "user/tls/bridge.c"), *sources,
            "-o", str(work / "check")], check=True)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        context.load_cert_chain(work / "server.pem", work / "server.key")
        context.set_alpn_protocols(["http/1.1"])
        default_context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        default_context.minimum_version = ssl.TLSVersion.TLSv1_2
        default_context.load_cert_chain(work / "default-server.pem", work / "default-server.key")
        default_context.set_alpn_protocols(["http/1.1"])
        def select_identity(tls, name, _):
            if name == "minik-default.local":
                tls.context = default_context
        context.sni_callback = select_identity
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen(4)
            listener.settimeout(0.1)
            stop = threading.Event()
            failures = []
            def serve():
                while not stop.is_set():
                    try:
                        client, _ = listener.accept()
                    except socket.timeout:
                        continue
                    except OSError:
                        break
                    try:
                        client.settimeout(3)
                        with context.wrap_socket(client, server_side=True) as tls:
                            if tls.recv(4) == b"ping":
                                tls.sendall(b"pong")
                    except (ssl.SSLError, ConnectionError, TimeoutError):
                        pass  # Wrong CA/name/DER cases deliberately abort their handshakes.
                    except Exception as error:
                        failures.append(error)
                    finally:
                        client.close()
            thread = threading.Thread(target=serve)
            thread.start()
            try:
                # Broken handshakes can close sockets before their peer's final alert.
                result = subprocess.run([str(work / "check"), str(listener.getsockname()[1]),
                    str(work / "scoped.der"), str(work / "default.der")],
                    timeout=45)
                if result.returncode:
                    raise SystemExit(result.returncode)
            finally:
                stop.set()
                thread.join(timeout=5)
                if thread.is_alive():
                    raise RuntimeError("HOST TLS fixture failed to stop")
            if failures:
                raise RuntimeError(f"HOST TLS fixture server failed: {failures}")


if __name__ == "__main__":
    main()
