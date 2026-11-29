# nexusvl-remote integration guide (for crates/nexusvl-mobile and apps)

Mobile controls desktop NexusVL on the same Wi-Fi. Desktop side (`server` feature) is started by desktop app; mobile side uses Rust client here (`client` feature), wrapped by `crates/nexusvl-mobile` as UniFFI for Swift/Kotlin.
Design: `work/mobile/PLAN.md` 5.3, test record: `work/mobile/M2.md`.

## 1. Dependency

```toml
# crates/nexusvl-mobile/Cargo.toml
nexusvl-remote = { path = "../nexusvl-remote", default-features = false, features = ["client"] }
# Add "discover" on Android if Rust-side Bonjour discovery is desired; iOS usually does not (see section 4)
```

`client` does not depend on nexusvl-core; only reqwest (rustls + ring), tokio-rustls, tokio-tungstenite, spake2. Certificate validation does not use system root CAs, so mobile does not need `rustls-platform-verifier`.

## 2. Interfaces to wrap

| Rust | Purpose | Suggested app-facing form |
|---|---|---|
| `proto::PairLink::parse(s)` | Scanned string -> pairing link; None if not NexusVL QR | `parsePairLink(String) -> PairLink?` |
| `client::pair_qr(&link, &PhoneHello)` | QR pairing | `async pairQr(link, phone) throws -> Credentials` |
| `client::pair_code(host, port, "123456", &PhoneHello)` | Discovery + 6-digit pairing | `async pairCode(host, port, digits, phone) throws -> Credentials` |
| `Client::connect(creds)` / `Client::new(creds)` | Connect to paired computer (`new` does not connect) | one object per computer |
| `client.reconnect()` / `add_hosts(..)` / `credentials()` | Re-find after network change/discovery; get sorted hosts to persist | |
| `client.me()` `jobs()` `add(&AddJob)` `action(id, "pause")` `set_variant(id, i)` `choose_entries(id, ids)` `probe(url)` | Tasks | |
| `client.library(&LibQuery)` `asset(id)` `thumb(id)` `file_range(id, a, b)` `download_to(id, path, progress)` | Library, save to phone (resume supported; resume writes by offset, incomplete writes from interrupted previous attempt do not corrupt position) |
| `client.subscribe()` / `subscribe_every(max_interval)` -> `Subscription::recv()` | Real-time events, auto-reconnect on disconnect (`subscribe` probes up to 30s; nexusvl-mobile uses `subscribe_every(15s)`, PLAN 5.3) | |
| `client::error_code(&e)` / `remote_error(&e)` | Error code, download failure detail `fail`, pairing code attempts left `left` | wrap as typed error with `code` field |

`PhoneHello { name, platform }`: `name` appears on desktop as "Paired phones" and "From iPhone/Android" in download list (iOS 16+ `UIDevice.name` may return generic "iPhone", use it; Android use device name), `platform` is `ios` / `android`.

## 3. What to store and where

`Credentials { name, fp, hosts, port, token, device }`:
- `token` (device token, 256-bit) stored in iOS Keychain / Android Keystore; other fields can be in App Group/normal storage.
- `fp` (cert fingerprint) is computer identity: address may change, fingerprint does not. Bonjour discovery TXT contains `fp`; use it to recognize which computer and then `add_hosts`.
- After each successful `reconnect`, persist `credentials()` back (connected address sorted first).

## 4. Discovery

- **iOS**: prefer `NWBrowser`/Bonjour browsing `_nexusvl._tcp`; when TXT `fp` matches a paired offline computer, update hosts and probe.
- **Android**: can use NSD or Rust `discover` feature when enabled. Resolve host/port/fp and match to paired credentials.
- Do not trust discovery alone for identity; always pin by `fp` and use stored token.

## 5. Security

- TLS certificate pinning by paired fingerprint is required.
- Tokens never written to plain files/logs.
- Pairing codes/QR payloads are secrets; do not log.
- Handle revoked/expired tokens as explicit auth failure and require re-pair.

## 6. Behavior notes

- Reconnect should be resilient across Wi-Fi changes.
- Event subscription should tolerate disconnect/reconnect and duplicate/reordered events.
- Download-to-phone should show progress and support resume.
- UI should distinguish offline, connecting, unauthorized, and protocol errors.
