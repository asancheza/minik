# Native Gmail and Outlook

`minik-mail` is a bounded, allocation-free `no_std` mail model/parser and OAuth
state machine. Its optional `native` feature uses Minik's real TCP, DNS, TLS,
cryptographic entropy, SHA-256 and HTTP implementation. It does not render
provider login pages, implement IMAP/SMTP, create cloud applications, or supply
accounts, passwords, client secrets or sample mailbox fallbacks.

## Public-client configuration and consent

Construct `native::Client::new(Provider::{Gmail,Outlook}, &Config { client_id,
tenant })`. An empty ID returns `MissingConfiguration`; invalid configuration
returns an explicit error. IDs are public configuration, not credentials.
Outlook tenants supported here are `common`, `consumers`, and `organizations`.
Provider identity is immutable after construction (`provider()`).

For Google, register a **Desktop app** public OAuth client, enable Gmail API,
configure the consent screen/test users and any verification required for the
requested Gmail scopes. The code requests `gmail.readonly` and `gmail.send`,
uses fresh 256-bit state and a fresh 256-bit verifier, S256 PKCE, a loopback
redirect, and authorization-code exchange. It does not use Google's limited
device grant for Gmail. No client secret is required by this implementation.

Minik does not support binding `127.0.0.1` or selecting port zero. Therefore
`begin_google()` returns an actionable `LoopbackUnavailable`, not a fake sign-in.
For a host browser, explicitly create a private VM with forwarding such as:

```text
-netdev user,id=net0,hostfwd=tcp:127.0.0.1:HOSTPORT-:GUESTPORT
```

Call `begin_google_forwarded(GUESTPORT, HOSTPORT, &mut authorization_url)` and
open that URL in a trusted browser on the VM host. Google redirects to
`http://127.0.0.1:HOSTPORT/oauth2/callback`; QEMU forwards it to the genuine
native guest listener. The host listener must be bound **only to 127.0.0.1**,
not exposed publicly. Native `poll_google()` accepts the callback, validates
state/expiry, consumes the verifier, and exchanges the code over verified HTTPS.
The explicit `receive_google_callback()` / `finish_google_callback()` pair
splits callback reception and exchange for event-loop scheduling. Native
callback responses contain no code/token and use no-store/CSP headers.
This library does not launch or reconfigure VMs or provide a host-browser launcher.

An alternative trusted external loopback companion can first bind a port and
use `begin_google_handoff(port, &mut url)` /
`complete_google_handoff(private_callback_request_target)`. A browser on a
different machine without that callback route is **not** sufficient. Do not
put callback targets, authorization codes, verifiers or tokens in normal
browser history, serial logs, files, URLs sent to unrelated hosts, or UI status.

For Microsoft, register a public desktop/mobile client supporting the intended
personal/work accounts and enable public-client/device-code flows. Configure
delegated `Mail.Read`, `Mail.Send` and offline access. `begin_outlook()` obtains
device/user codes; `device()` exposes only the user code and trusted verification
URI for an external browser. `poll_outlook()` enforces provider poll intervals,
slow-down, expiry and denial. Neither provider is connected until a successful,
bounded, validated token response has been accepted.

`cancel_sign_in()` cancels pending authorization. `disconnect()` also wipes
session credentials. Access/refresh tokens live only in session memory; there
is no secure credential store and no unencrypted refresh-token persistence.
Expired tokens refresh before mail operations when possible; invalid grants or
HTTP 401 clear authorization. Refresh rotation preserves the previous refresh
token only when a successful refresh omits a replacement. No send is retried
automatically; `SendResult::Accepted` means provider acceptance, **not delivery**.

## Models, APIs and bounds

Use caller-owned/static or mapped models with `folders_into(cursor, &mut page)`,
`list_into(folder_id, cursor, &mut page)` and `read_into(id, &mut message)` on
native 64 KiB stacks. By-value convenience wrappers exist for callers with
sufficient stack but are not the recommended desktop interface.

| Model/resource | Bound |
| --- | --- |
| Folder page | 32 folders; `id` 192 bytes, `name` 256 bytes |
| Message page | 12 summaries; opaque next cursor 768 bytes |
| Summary | ID 192, sender 256, subject 256, preview 512 UTF-8 bytes |
| Read/send plain body | 16 KiB; encoded send request also bounded to 32 KiB |
| Access/refresh token | 4096 bytes each, never debug-formatted |
| JSON | 1024 tokens, depth 12, encoded string 64 KiB |
| MIME tree | Depth 8, UTF-8 plain text; unsupported encodings are explicit errors |
| Native request storage | 82 owned 4 KiB pages, reused across all requests |
| HTTP | 4 KiB response headers, 256 KiB body, existing receive/time budgets |
| Forwarded callback | 4096-byte request and 1-second receive budget |

Gmail labels have no pagination; more than 32 labels returns `Limit` rather
than silently hiding folders. Outlook folder and message pages retain their
validated `@odata.nextLink`; Gmail retains/encodes its opaque `nextPageToken`.
Gmail list IDs are hydrated with metadata requests. Graph read requests ask
for `outlook.body-content-type="text"`. HTML-only mail/remote inline attachments
are unsupported; no JavaScript executes and no remote images/content are loaded.
Gmail multipart JSON selects a non-attachment plain part, decodes base64url,
and supports UTF-8/US-ASCII RFC 2047 B/Q header words. Sending Gmail constructs
folded RFC 2047 subjects and base64 UTF-8 MIME; Outlook uses escaped JSON text.
Oversize, malformed, duplicate JSON keys, header injection, unsafe controls,
unsupported charset and non-UTF-8 bodies produce explicit errors.

All provider/API/OAuth endpoint URLs are fixed HTTPS origins. Authenticated
requests never follow or replay **any** redirect. Graph pagination URLs must
match the exact HTTPS provider host and requested collection; credentials
cannot be forwarded to arbitrary next links. Legacy unauthenticated HTTP GET
and streaming behavior is unchanged.

The library changes no kernel rules, global limits, trust roots or user stacks.
It owns one bounded VM region, eagerly faults its 82 pages, clears it and
unmaps it on drop. Desktop callers must budget their own full TLS ELF/BSS and
models using per-process syscall 193, not aggregate memory syscall 195.

## Verification

```sh
cargo test --offline -p minik-mail
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev python3 tools/mail-providers.py
```

Run from the repository worktree. The Docker command creates only private
`build/mail-proof` ISO, disk, certificates and logs; uses production Mozilla
roots **plus** an additive disposable test CA; redirects test DNS only in its
new container; and exercises actual native Gmail forwarded callback/token
exchange, Outlook device flow, inbox/list/read/pagination/refresh/send, bad
status/HTML/redirect rejection, auth-header/body framing and request cleanup.
`proof` is an opt-in native test binary, not a published mailbox application.
It uses the default 512-page process limit, 64 KiB stacks and 128 MiB guest.
Local fixtures are explicitly marked and never claim real account consent or
delivery. Live sign-in needs registered client IDs, user consent and the
configured browser/callback route; those are not supplied.

Official references consulted:

- [Google installed/public app OAuth and PKCE](https://developers.google.com/identity/protocols/oauth2/native-app)
- [Gmail message get](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.messages/get)
- [Gmail message send](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.messages/send)
- [Microsoft device authorization](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-device-code)
- [Graph message list](https://learn.microsoft.com/en-us/graph/api/user-list-messages?view=graph-rest-1.0)
- [Graph sendMail and acceptance semantics](https://learn.microsoft.com/en-us/graph/api/user-sendmail?view=graph-rest-1.0)
