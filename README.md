# Airloom

Stream desktop audio to a browser on your local network.

Run Airloom on the computer that plays the sound. Open its address on a laptop, phone or tablet, enter the pairing code, and listen. The listening device needs only a browser.

![The Airloom sender showing a pairing code, next to the browser listener playing audio](docs/airloom.png)

- **Lossless transport.** Stereo 32-bit float PCM, with no audio codec.
- **Low latency.** A 20 ms playback buffer, or 85 ms for busy Wi-Fi.
- **Clock correction.** The listener follows small clock differences between devices, so delay does not build up.
- **Any output.** Pick a device, a channel pair, or a 5.1/7.1 downmix.
- **One small executable.** No installer, driver, account or cloud service.

## Requirements

| Role | Needs |
|---|---|
| Sender | Windows 10 or 11, x64 |
| Listener | A current browser with Web Audio and WebSocket support |
| Network | Both devices on the same private IPv4 subnet |

## Quick start

1. Download `airloom-*-windows-x64.exe` from [Releases](https://github.com/lapkomo2018/airloom/releases), or [build it](#build).
2. Open it, choose an audio output and a local network, then select **Start sharing**.
3. If the firewall asks, allow access on **private networks** only.
4. Open the displayed address on the other device and enter the 8-digit code.
5. Select **Start listening** and keep the tab open.

Airloom does not mute the source. To hear sound only on the listener, turn down the speakers or play to an unused output and share that one.

## Troubleshooting

| Problem | Try |
|---|---|
| The page does not open | Check that both devices are on the same subnet. Guest Wi-Fi often isolates devices. Check the firewall rule for private networks. |
| Sound breaks up | Switch to **Stable**, or use wired Ethernet or 5 GHz Wi-Fi. |
| Connected, but silent | Check that the application plays to the output selected on the sender. |
| Playback stops on a phone | Keep the screen on and the tab open. Mobile browsers can suspend background tabs. |
| "Another listener is connected" | Stop the other listener. Airloom serves one at a time. |

## Security

**Audio and pairing codes travel unencrypted over HTTP and WebSocket. Only share on a network you trust.** Do not forward the port to the internet.

- The sender listens on the one private address you select, and only while sharing.
- It accepts connections only from that subnet and checks the `Host` and `Origin` headers.
- Each session has a new random 8-digit code. Five wrong attempts block pairing for up to 30 seconds.
- Everything played to the selected output is shared, including notifications. The microphone is never opened.

## Limitations

- The sender runs only on Windows. It relies on WASAPI loopback capture.
- One listener at a time.
- The buffer setting is not the total delay. Capture, the network, the browser and the audio hardware add to it. Bluetooth headphones can add much more.
- 48 kHz stereo uses about 3.1 Mbit/s.
- Protected or exclusive-mode audio may not be available for capture.

## Build

Install [Rust](https://rustup.rs) for `x86_64-pc-windows-msvc`, and the Visual Studio C++ Build Tools with a Windows SDK. Then run:

```powershell
cargo build --locked --release
```

The executable is `target/release/airloom.exe`.

## Test

```powershell
cargo fmt --check
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked --release
node tests/quality.cjs
```

Tests use synthetic audio and `127.0.0.1`. They never capture sound. Node.js is needed only for the resampler and clock-drift checks.

To try the listener without real audio, run this and open the printed address. The session lasts 45 seconds.

```powershell
cargo test --release fixture -- --ignored --nocapture
```

Before you connect, you can paste `tests/render.js` into the browser console to check the full rendering path offline.

## How it works

| Path | Purpose |
|---|---|
| `src/audio.rs` | Output list, loopback capture, channel routing |
| `src/net.rs` | HTTP page, pairing, WebSocket stream |
| `src/main.rs` | Sender window |
| `web/dsp.js` | Resampling and clock-drift correction |
| `web/player.js` | Pairing, scheduling and playback |
| `build.rs` | Bundles the page and draws the icon |

The sender serves the page at `/` and the stream at `/stream`, on port 8766 or another free port if that one is taken. The first WebSocket message is the pairing code. The reply is `f32 <sample rate>`, or an error word.

Audio follows in binary messages of up to 10 ms. All values are little-endian:

| Offset | Type | Value |
|---|---|---|
| 0 | `u32` | Sender time in milliseconds |
| 4 | `u32` | Position of the first frame. A jump marks a gap. |
| 8 | `f32` pairs | Interleaved left and right samples |

When rates match and clocks agree, samples are copied unchanged. Otherwise the listener uses windowed-sinc interpolation. Late blocks are dropped, and short fades hide gaps.

## Release

Set `version` in `Cargo.toml`, run `cargo build` to update the lockfile, and commit both. Then push a matching tag:

```powershell
git tag v1.0.0
git push origin v1.0.0
```

The release workflow tests, builds, and attaches the executable, its checksum and third-party licenses to a draft release. Review and publish the draft on GitHub.

## License

[MIT](LICENSE). Each release includes the license texts of bundled dependencies in `THIRD-PARTY-LICENSES.txt`.
