# Arwiland / Failand

Arwiland is a Windows dynamic-island-style desktop overlay with media controls, notifications, a command palette, global shortcuts, and fixed-Cairo prayer times.

## Features

- **Cairo prayer schedule:** uses Cairo coordinates and the `Africa/Cairo` timezone rules, including daylight-saving changes. Times are a local PrayTime-compatible estimate, not an official mosque timetable; check local congregation times when they differ.
- **Prayer alerts:** optional arrival and advance notifications, per-prayer lead times, and a local alert-sound picker. Preferences are saved under `%APPDATA%\arwiland\state.json` on Windows.
- **Aeri integration:** connects to Aeri's loopback Stream Deck WebSocket at `ws://127.0.0.1:26540`. Enable **Settings → Connections → Stream Deck** in Aeri. The client does not send a browser `Origin` header or connect to a remote host.
- **Safe protocol profiles:** basic Aeri transport commands are available when connected. Advanced seek/queue commands are enabled only after explicitly selecting the verified Aeri 0.5.2 source profile; unknown installed versions retain the safe `aeri-unverified` behavior.
- **Command palette:** opens real Google, YouTube, and GitHub search URLs. Optional YouTube Data API results require `ARWILAND_YOUTUBE_API_KEY` in the user environment. No search results are fabricated when the key or network is unavailable.
- **Read-only downloads index:** an Aeri `downloads.json` can be selected for local search. Files open with the default player only when requested; the index is never modified and Aeri offline playback is not claimed.
- **Global shortcuts and media source selection:** configurable Windows hotkeys, Aeri/SMTC source selection, and local alert playback.

## Build on Windows

Install Rust stable and the MSVC target, then run:

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --release --target x86_64-pc-windows-msvc
```

The executable is written to `target/x86_64-pc-windows-msvc/release/arwiland.exe`.

The `Windows portable build` GitHub Actions workflow checks the Windows target, runs tests, builds the release executable, and uploads `arwiland-windows-x86_64.zip` as an artifact. A successful artifact is required before calling the portable package verified.

## Aeri notes

Aeri's remote protocol is loopback-only and has no authentication. Do not expose that socket to other machines. The application deliberately rejects non-loopback URLs. Aeri's local downloads do not have a supported WebSocket search/play command in the referenced protocol, so this application keeps that integration read-only.

## License

MIT. See `LICENSES.md` for bundled notices.
