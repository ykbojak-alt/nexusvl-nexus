# Remote control: what the App needs to integrate (iOS / Android)

`nexusvl-mobile` wraps the `nexusvl-remote` client as `RemoteHub` (`src/remote/`), for Swift/Kotlin: pairing, connection, desktop tasks, desktop library, save to phone, "wait for computer online" queue, merged "all devices" view.
Protocol and security details: `crates/nexusvl-remote/CLIENT.md`, `work/mobile/M2.md`; implementation and test record: `work/mobile/M2b.md`.

Swift method names are camelCase (`pairQr(text:)`, `setActive(active:)`), Kotlin same; errors are `MobileError.Failed(detail:)` / `MobileException.Failed` like other local APIs.

## 1. Setup

```swift
let core = try MobileCore(o: InitOptions(...))                      // local core, see work/mobile/M1.md section 3
let hub = try RemoteHub(core: core,
                        options: RemoteOptions(phoneName: UIDevice.current.name,   // used for "Paired phones" / "From iPhone" on desktop
                                               cacheDir: <Caches dir>),            // desktop library thumbnails cached at <cacheDir>/nexusvl-remote-thumbs/
                        secure: KeychainStore())                    // see section 2
hub.setListener(listener: MyRemoteListener())                       // see section 5
hub.setActive(active: true)                                         // App foreground; false in background
```

- Create one `RemoteHub` at app startup and keep it (like `MobileCore`). Construction does not connect; it only reads paired computers (`<dataDir>/remote/computers.json`).
- `setActive(true)`: connect to all paired computers (one WebSocket per computer, TLS cert pinned by fingerprint from pairing); auto-reconnect on disconnect, probe at most every 15s (PLAN 5.3).
  `setActive(false)`: disconnect all (iOS does not look for computers in background: no server, no push). Call on iOS `scenePhase` changes, Android `ProcessLifecycleOwner` onStart/onStop.
- On foreground return, or when discovery (section 3) recognizes an offline computer, probe immediately without waiting reconnect interval.

## 2. Secure storage callback (tokens stored only here)

```swift
final class KeychainStore: SecureStore {           // UniFFI-generated protocol
    func read(key: String) -> String?              // return nil if missing
    func write(key: String, value: String) -> Bool // return false if write fails: pairing fails, do not leave computer without token
    func delete(key: String)
}
```

- **iOS**: Keychain `kSecClassGenericService`, `kSecAttrService` = app identifier, `kSecAttrAccount` = key, `kSecAttrAccessible` = `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`
  (do not backup token to another phone: token is issued by computer for this phone). If Share Extension also sends tasks, use same Keychain Access Group.
- **Android**: AES-GCM key in Android Keystore (`KeyGenParameterSpec`, `setUserAuthenticationRequired(false)`), encrypt value and store in SharedPreferences;
  or `androidx.security:security-crypto` `EncryptedSharedPreferences`.
- Key format `nexusvl.remote.token.<cert-fingerprint>`, value is 256-bit device token (43 chars). **Rust never writes token into any file**; `computers.json` contains only name, hosts, port, timestamps.
- Callback may be called on any thread (app thread, Rust background thread), must be thread-safe; Keychain/Keystore are. Do not call `RemoteHub` from callback.

## 3. Discover computers

- iOS: use `NWBrowser`/Bonjour to browse `_nexusvl._tcp`; when TXT contains `fp` matching a paired offline computer, call `hub.addHosts(fp, hosts)` and probe.
- Android: can use `nsd`/`discover` feature where enabled; otherwise same principle - resolve host/port and update known hosts.
- `fp` (cert fingerprint) is computer identity: addresses can change, fingerprint does not. After successful reconnect, persist `credentials()` back (connected address moved first).

## 4. Pairing

- QR: `parsePairLink` -> `pairQr(link, phoneHello)`.
- 6-digit code: discovery gives host/port, then `pairCode(host, port, "123456", phoneHello)`.
- On success store credentials metadata in app storage and token via `SecureStore`; hub reloads/uses paired computer list.

## 5. Listener/events

`RemoteHub` emits updates through listener/callbacks for:
- computer online/offline state
- task/job list updates
- library query results/asset updates
- transfer/save-to-phone progress
- errors with stable codes/details

UI should treat events as source of truth and be tolerant of reconnects/reordering.

## 6. Common flows

- **Pair**: scan QR or enter code -> save credentials -> `setActive(true)`.
- **Add download on desktop**: call remote add/probe endpoints; show desktop job in task list.
- **Save to phone**: request file range/download_to with progress; support resume by offset.
- **Background**: on iOS set inactive; on Android follow process lifecycle. On foreground reconnect quickly.

## 7. Notes

- Keep UX explicit when computer is offline/unauthorized/token revoked.
- Do not log tokens, QR payload secrets, or raw pairing codes.
- Certificate pinning is mandatory; never fall back to system-trust-only for paired remote.
