# Photo Booth and the macOS camera companion

Photo Booth is a built-in MinikWM app (Applications / app search), not FaceTime.
It previews real camera JPEG frames and saves a photo only after **Photo / Space**.
There are no calls, UVC driver, microphone access, filters or video recordings.
It does not change MDP4 preferences, wallpaper/workspace persistence or audio.

**Qualification:** source/HOST implementation, not a qualified guest camera path.
The Swift app builds and synthetic ImageIO JPEGs decode with the actual Minik
C/Rust image decoder. Rust metadata includes the full native WM. These are not
camera captures, a linked native build, or proof of UTM connectivity.
The frozen release `1b12864` does not contain this app. No ISO is changed here.

## Trust and local transport

The companion binds **IPv4 127.0.0.1:9841 only**, over TLS 1.2 or newer, without
Bonjour, LAN listeners, discovery or cloud services. One authenticated HTTPS
`GET /frame` returns the latest bounded JPEG; there are no uploads or redirects.
Each explicit companion Start creates a new 256-bit bearer token using Apple's
Security framework. Stop/close revokes it, closes connections, stops/releases
AVCaptureSession and discards the in-memory frame. Nothing automatically saves
camera images on the Mac.

Minik connects to an explicitly entered private/loopback IPv4:port. It verifies
the server name **`minik-camera.local`**, certificate chain/signatures and time
validity using established mbedTLS and an explicitly imported **single DER CA,
at most 8192 bytes**, `/data/camera-ca.der`. The new `minik_user::Tls::open_with_ca`
copies that CA into its exclusively leased connection arena. It does not merge
with or modify compiled roots; freeing the session frees and zeroes that arena.
Normal `Tls::open`, HTTP clients and their existing trust bundle are unchanged.
There is **no plaintext or no-verify fallback**; the token is sent only after a
successful verified TLS handshake. The CA is public, not a private key.

The camera token and endpoint edits are memory-only and never enter MDP4 or
application logs. The token is masked in Minik. Share it only with the intended
guest: possession authorizes reading frames while the companion is sharing.
This is not isolation from an administrator, a debugger running as the same
Mac user, or a compromised host/guest OS. Do not copy private keys into Minik.

**UTM gate remains pending:** a guest's `127.0.0.1` is the guest, not the Mac.
The initial endpoint is deliberately only a placeholder. A separately approved,
local-only forwarding path must terminate at the Mac's existing loopback TLS
listener. This implementation neither configures forwarding nor changes UTM,
guest networking, live VM disks/configuration or host firewall/trust. Do not
solve reachability by changing the companion to bind `0.0.0.0` or a LAN address.

## Prepare an identity explicitly

The companion requires **macOS 15+** so `SecPKCS12Import` can use
`kSecImportToMemoryOnly`: no Keychain import or system trust installation.
Use your own password-protected PKCS#12 server identity whose leaf has
`subjectAltName=DNS:minik-camera.local`, EKU `serverAuth`, and chains to the
public CA you will copy to the guest. The app keeps the identity only in memory.
The password is cleared from the field after each Start attempt.

For a dedicated local identity, the following are **manual user commands**,
not run by the app/build/tests. They create encrypted private keys outside the
repository and prompt for passwords. Use an existing supported OpenSSL:

```sh
umask 077
mkdir -m 700 "$HOME/.minik-camera"
cd "$HOME/.minik-camera"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 \
  -keyout ca.key -out ca.pem -days 365 \
  -subj "/CN=My local Minik camera CA" \
  -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=critical,keyCertSign,cRLSign"
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 \
  -keyout camera.key -out camera.csr -subj "/CN=minik-camera.local"
printf '%s\n' 'basicConstraints=critical,CA:FALSE' \
  'keyUsage=critical,digitalSignature' 'extendedKeyUsage=serverAuth' \
  'subjectAltName=DNS:minik-camera.local' > camera.ext
openssl x509 -req -in camera.csr -CA ca.pem -CAkey ca.key -CAcreateserial \
  -out camera.pem -days 90 -extfile camera.ext
openssl pkcs12 -export -inkey camera.key -in camera.pem -certfile ca.pem \
  -out camera.p12 -name "Minik camera"
openssl x509 -in ca.pem -outform DER -out camera-ca.der
openssl x509 -in ca.pem -noout -fingerprint -sha256
```

Keep the encrypted keys and `.p12` on the Mac, outside source control. Copy
**only** the public `camera-ca.der` to `/data/camera-ca.der` in the intended
guest using an already approved file-transfer mechanism. Compare its SHA-256
certificate fingerprint out of band before trusting it. No build/test script
generates a real identity or installs a CA. Test PKI is ephemeral and synthetic.
Renew certificates before expiry; ensure the guest's UTC clock is correct.

## Build, open, pair and stop

From the repository, `bash tools/camera-companion/build.sh` compiles
`target/Minik Camera Companion.app`; it does not install, launch, sign, request
TCC permission or activate a device. Copy/install the app only explicitly.
For local development, sign the built app explicitly using your chosen signing
identity (or an ad-hoc `codesign --force --sign -` for local testing), then open
it in Finder or with `open "target/Minik Camera Companion.app"`.
Signing/TCC behavior and real hardware operation still need their runtime gate.

1. In the visible companion, choose the `.p12`, enter its password and click
   **Start sharing camera**. Only this action can request macOS Camera permission.
   The app never asks for Microphone permission. Denial/restriction is visible;
   change it yourself in macOS Privacy & Security > Camera, then Start again.
2. Built-in camera is the default. After permission, the selector lists available
   cameras. Stop before choosing another. A missing selected device is an error,
   not a silent switch to another camera. No camera/encoder/listener/runtime
   error is replaced by a demo image.
3. In Minik Photo Booth, **Addr / E** edits the approved local TLS destination;
   Enter applies, Esc cancels. **Pair / P** enters the companion's current token.
   Install/verify the public CA first; do not enter private keys.
4. **Run / R** opts into preview. A usable view says `LIVE real JPEG` with its
   sequence. **Photo / Space** saves the displayed fresh frame, not a fixture
   or a later unrelated frame. A pending fetch is cancelled first. Save pauses
   preview and reports the resulting filename; Run resumes explicitly.
5. **Stop / S**, closing, minimizing or leaving its workspace stops the Minik
   preview and discards its image. A canceling worker owns its bounded buffers
   until retirement; it cannot publish into a closed window. An explicit Save
   already running must finish/report before window close or WM quit.
6. To release the **Mac camera**, also click the companion's **Stop / revoke
   pairing** or close/quit it. Minik Stop alone cannot release a separately
   running host app's camera. The companion remains visibly marked SHARING
   while its camera session is active, even if a frame conversion fails.

## Photos, resource bounds and failures

Photos are ordinary **JPEG, 320x240**, under
`/data/Camera/Photo-<guest-ms>-<sequence>-<nonce>.jpg`, readable by existing
Photos/Preview/Files image tooling. This is the transported preview resolution,
not a claim about sensor resolution. The companion reports the observed source
dimensions once real frames arrive; no sensor resolution/cadence was measured
during source/HOST validation.

The companion requires the bounded VGA (640x480) capture preset and rejects
larger/invalid delivered samples. It checks presentation timestamps against
AVCaptureSession's synchronization clock before publishing frames.
Apple ImageIO encodes JPEG at quality 0.75. Core Image aspect-fits the camera into
320x240 with black bars, no filter or mirrored-photo claim. Encoding is capped
at four frames/second; Minik polls no faster than twice/second, with a new TLS
connection per request. **Neither number is a measured delivered frame rate.**
TLS negotiation, device cadence, CPU, guest memory and networking can reduce it.
No Full HD, realtime-FPS or UTM-performance promise is made.

The companion retains one latest JPEG (192 KiB maximum), discards late camera
frames, admits one TLS request at a time, caps headers at 2048 bytes and closes
slow connections after two seconds. Minik holds at most one displayed packet
and one worker packet (each contains a 192 KiB JPEG and 320x240 RGBA), plus
temporary decoder scratch up to 4 MiB and the established 512 KiB TLS arena.
Requests use the existing task-scoped cancellation/deadline mechanism and a
five-second total budget. No framebuffer or decoder is shared unsafely between
the worker and WM; completion is acquire/release published. Decoder contention,
budget/quota failures and cancellation are explicit, not hidden frame queues.
The WM consumes a completion only after the worker releases its packet reference;
publishing `done` alone does not permit a third packet during preview-to-Save.
Every worker exit notifies the event-driven desktop after that release. Visible,
enabled preview uses explicit next-poll and frame-expiry deadlines; OFF, hidden,
and pending-worker states do not schedule expired polling deadlines. An explicit
Save still drains its completion while the window is hidden.

Frames older than two seconds (including server age plus whole request latency),
repeated sequences, slow/truncated/malformed/oversized responses and disconnected
sources cannot become captures. Expired previews disappear instead of looking
live. A missing frame, rejected token, wrong CA/name/clock, unavailable camera,
denied permission or network failure is visible. Recovery is an explicit Run,
pairing correction or companion Start, not background reconnection forever.

Saving reuses the established staged VFS writer: capacity check, exclusive
`.pending` create, complete write/close, flush, **atomic no-replace** rename, then
flush. An existing photo is never silently overwritten, including after app
restart. Unsupported filesystem, quota, read-only/full disk, write/close/flush
or collision errors are reported. A final-flush error explicitly distinguishes
"visible but durability unconfirmed"; inspect Files before repeating. Interrupted
`.pending` files are not advertised as photos. Guest crash consistency is not
qualified by HOST fixtures.

## Reproducible checks and outstanding gates

Device-free macOS HOST checks:

```sh
bash tools/test-photo-booth-host.sh
bash tools/camera-companion/build.sh
cargo test -p minik-apps --lib --offline -- photo_booth:: image::tests::
python3 tools/test-request-control.py
python3 tools/test-whiteboard-host.py
python3 tools/test-tls-roots.py
```

These cover bounded input/authentication/freshness, collision/failure propagation,
Apple's synthetic JPEG -> actual Minik image decoder, cancellation/deadlines and
the reused staged writer's HOST fault-injection/no-overwrite behavior.
They never open devices or launch the companion. The storage harness is explicitly
HOST API simulation, not native syscalls or a real guest disk. The decoder and
protocol implementations are the real sources, not substitute decoders.

`MBEDTLS_DIR=/path/to/existing/mbedtls python3 tools/test-camera-tls.py`
is a separate **real C bridge + real mbedTLS HOST TLS** gate. It builds against
existing sources/config, runs an ephemeral loopback TLS server with disposable
test certificates, and checks correct/wrong CA, wrong hostname, malformed/trailing
DER, input bounds, session isolation and unchanged default-root behavior.
It does not download/install dependencies, alter global trust or run a camera.
Without that vendor/toolchain it exits **BLOCKED**, never substitutes a fake
native library. Record its result separately from Swift checks/Rust metadata.

**Recorded HOST C/TLS result (2026-12-29): PASS**, source revision
`1f2da7b43a1cf17c409263f6ea2437bae6cc8e45`. The authorized toolchain owner ran the
real bridge/handshake gate with mbedTLS 3.6.8 vendor revision
`82e69999f91126589a28b70dd75b69fbcabe2711`, Debian cc 12.2.0
(`aarch64-linux-gnu`) and OpenSSL 3.0.22, offline with disposable loopback test PKI.
Both trust-isolation directions and successful legacy default-root connections
passed, along with the negative CA/name/DER/bounds cases. This result is HOST C
and TLS interoperability only, not a native guest build or camera qualification.

Still required before claiming end-to-end operation: real linked native build
with the actual C toolchain; explicitly approved host-loopback/guest path; manual
macOS launch/signing/TCC/device Start/Stop checks; real preview/capture/JPEG reopen
in Minik; guest save failure/capacity/durability tests; disconnect/stale-frame/
cancellation/WM-responsiveness observations; measured source dimensions and
delivered cadence. No such camera/device/VM gate is authorized or run by these
source tests.
