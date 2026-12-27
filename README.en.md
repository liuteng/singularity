<p align="center">
  <img src="assets/logo.png" width="96" height="96" alt="">
</p>
<h1 align="center">Singularity</h1>
<p align="center"><strong>Use Codex from Claude Code and OpenAI clients. Switch computers without changing the client URL.</strong></p>
<p align="center">
  <a href="README.md">简体中文</a> · English
</p>
<p align="center">
  <a href="https://github.com/liuteng/singularity/releases">Downloads</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#connect-another-computer">Device sharing</a> ·
  <a href="docs/bridge.md">API guide</a> ·
  <a href="apps/station/README.md">Self-hosting</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

Singularity is a desktop gateway built with Rust and GPUI. It connects clients to Codex through the desktop app’s bundled CLI or a standalone CLI. Use it on one computer without joining a station, or send requests to another device that has granted you access.

<p align="center">
  <img src="docs/images/home.png" width="760" alt="My Codex dashboard on macOS with CLI, sign-in, gateway, sharing and client settings">
  <br>
  <sub>The macOS example uses a simulated account and the default gateway port, 8787.</sub>
</p>

- **Two APIs on one port.** Discover models and use OpenAI Responses, Chat Completions or Claude Messages.
- **Model mappings.** [Nine built-in mappings](docs/bridge.md#内置映射) pair Claude names with distinct Codex models. Edit a target or [add a custom alias](docs/bridge.md#自定义别名).
- **Streaming and tools.** A persistent Codex App Server supports SSE, session reuse and multiple tool calls and results per turn.
- **Device sharing.** Grant access per device. Iroh prefers a direct connection and can fall back to a relay. Switching providers only affects new requests.

## Downloads

Choose a ZIP under **Assets** on [GitHub Releases](https://github.com/liuteng/singularity/releases). [Check the download](docs/releasing.md#校验下载) against the same release’s `SHA256SUMS.txt`. If the assets are unavailable, [build from source](#build-from-source).

| Platform | Archive suffix | Launch |
| --- | --- | --- |
| macOS 14+ · Apple Silicon / Intel | `*-macOS-Universal.zip` | Extract and open `Singularity.app` |
| Windows 11 x64 · developer preview | `*-Windows-x64.zip` | Extract the entire ZIP and run `Singularity.exe` |

The macOS app uses an ad hoc signature and has not been notarized. The Windows app is unsigned. [Native Windows UI and inference testing](docs/windows.md) is pending.

> [!IMPORTANT]
> On macOS, devices on the same private subnet can use your selected provider without a password by default. Windows allows only local requests by default. LAN traffic uses plain HTTP. Keep the gateway off the public internet. Requests use the provider’s quota.

<details>
<summary>Allow only local requests on macOS before first launch</summary>

Run this in Terminal before opening the app with its default data directory. You can change LAN access later in **设置** (Settings).

~~~sh
dir="$HOME/Library/Application Support/Singularity"
mkdir -p -m 700 "$dir"
printf off > "$dir/lan"
~~~

</details>

## Quick start

**Local use.** Sign in to Codex Desktop or the [standalone CLI](https://github.com/openai/codex). In **我的 Codex → 启动诊断** (Startup diagnostics), check that the App Server is running and the account is signed in. If Singularity finds the bundled CLI, you can skip installing a separate one. You can use the local gateway without joining a station.

**Remote use.** Only the provider needs Codex. [Connect another computer](#connect-another-computer), then return here to configure the client.

Open **客户端接入** (Client setup) and copy the full base URL, including its path. If a key is required, use `local` as a placeholder. Keep real API keys out of the gateway.

| Client | Base URL | Example model ID |
| --- | --- | --- |
| OpenAI-compatible clients, Codex | `http://127.0.0.1:8787/openai/v1` | `gpt-6.2-sol` |
| Claude Code, Claude Desktop | `http://127.0.0.1:8787/claude` | `claude-sonnet-5-6` |

**Include `model` in every inference and token-counting request.** Choose an ID from the selected provider’s `data` array. The IDs above are examples. Missing models and the names `default`, `codex` and `claude-codex` return HTTP 400. Refresh the lists after switching providers.

Check the gateway on the computer running Singularity. Expect `{"status":"ok"}` and two model lists with a `data` array. These requests do not run inference. In Windows PowerShell, use `curl.exe` in place of `curl`.

~~~sh
curl -fsS http://127.0.0.1:8787/health
curl -fsS http://127.0.0.1:8787/openai/v1/models
curl -fsS http://127.0.0.1:8787/claude/v1/models
~~~

A successful health check confirms that the local HTTP gateway is listening. The model lists come from the selected provider’s cache and may be empty. To test inference, start a new chat with a listed model and ask it to reply with “OK”.

To try Claude Code from a macOS terminal, run the following command. The environment settings apply only to this invocation. Sending a message uses the selected provider’s quota.

~~~sh
ANTHROPIC_BASE_URL=http://127.0.0.1:8787/claude ANTHROPIC_AUTH_TOKEN=local claude --model claude-sonnet-5-6
~~~

Keep the serving Codex CLI on its original configuration. If you use Codex as a client, give it a [separate provider profile](docs/bridge.md#openai-和-codex) to avoid routing requests back into the gateway.

## Connect another computer

To use a desktop’s Codex from a laptop, run Singularity on both computers.

1. On **both devices**, open **中转站** (Station). Join the same station with an `SG-` invitation. For reviewed invitations, retry with the same code after approval and before expiry. If the administrator allows open enrollment, select **直接加入** (Join directly). Use **刷新加入方式** to refresh the policy.
2. On the **desktop**, find the laptop under **中转站 → 同站设备** (Station → Devices). Under **对方访问本机** (Access to this computer), click **允许访问本机** and then **确认授权** (Confirm access) below the row.
3. On the **laptop**, find the desktop in the same list. When **本机访问对方** (Access to the other computer) shows **已授权** (Allowed), click **使用此设备 → 确认切换** (Use this device → Confirm switch). Check for **使用中** (In use). Keep the laptop’s local client URL and start a new chat to avoid sending earlier messages to the new provider.

<p align="center">
  <img src="docs/images/station.png" width="760" alt="Station device list showing independent permissions in each direction, access controls and the selected provider">
  <br>
  <sub>In this example the Mac mini is the active provider. This computer can use the Windows laptop’s Codex. The laptop has no reciprocal access.</sub>
</p>

Refresh the model list on the laptop and check the active provider and connection path in **中转站**. The app reconnects on restart with the same device ID and needs no new invitation.

**Upgrading on macOS**

Singularity now stores the device key in `~/Library/Application Support/Singularity/identity`. Keep this file private. The first upgrade from a Keychain build creates a new device ID and leaves your Codex sign-in intact. Rejoin the station on the upgraded device and renew the relevant grants. On each client, select the provider’s new ID. A client that still targets the old ID can get HTTP 503 with `Selected node offline`. Removing the old station entry does not switch clients automatically.

For a custom station, open **中转站 → 手动配置**, enter the IP address, hostname or HTTPS URL, then use **测试连接** and **保存配置**. Singularity discovers the station key automatically. A saved destination takes effect on the next join. Verify any key change with the operator before accepting it.

Station members can see online devices and their network addresses. The selected provider receives request content. Pausing station sharing clears grants and leaves LAN access unchanged. Leaving a station clears station permissions and routing once confirmed. On macOS, use `⌘Q` to quit. On Windows, close the last window.

## Build from source

On macOS, install Git, Xcode and stable Rust. Quit any instance using the same data directory first. The default test suite requires Python 3.9+ and uses simulated inference.

~~~sh
git clone https://github.com/liuteng/singularity.git
cd singularity
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
cargo run --locked -p singularity-desktop
# After quitting the app
./scripts/check.sh
~~~

On Windows 11 x64, install Rust stable with the MSVC toolchain, Visual Studio C++ Build Tools, the Windows SDK and Python 3.9+. Run `.\scripts\package-windows.ps1` from the repository root in PowerShell. See [Windows build and testing](docs/windows.md#在-windows-上原生编译).

Detailed guides are in Chinese. See [first launch and troubleshooting](docs/README.md), [API examples](docs/bridge.md), [architecture](docs/design.md), [Ubuntu deployment](apps/station/README.md) and [packaging](docs/releasing.md).

[Contribute](CONTRIBUTING.md) · [Report a bug](https://github.com/liuteng/singularity/issues) · [Report a security concern privately](SECURITY.md#reporting-a-security-issue)

Singularity is licensed under [MIT](LICENSE).

## Open source dependencies

On the provider, Singularity runs `codex app-server --stdio` using the bundled or standalone [Codex CLI](https://github.com/openai/codex). It uses JSON-RPC to reuse sessions and stream replies.

| Project | How Singularity uses it |
| --- | --- |
| [GPUI](https://crates.io/crates/gpui) · [Lucide](https://lucide.dev/) | GPUI renders the desktop interface and handles input. Lucide supplies the icons. |
| [Tokio](https://github.com/tokio-rs/tokio) · [Axum](https://github.com/tokio-rs/axum) | Handle concurrent requests and stream responses and tool calls to clients over SSE. |
| [Iroh](https://github.com/n0-computer/iroh) · [Iroh Relay](https://crates.io/crates/iroh-relay) | Connect devices over QUIC, trying hole punching first and falling back to a relay. |
| [Reqwest](https://github.com/seanmonstar/reqwest) · [Serde](https://github.com/serde-rs/serde) | Fetch station settings over HTTPS and decode configuration and API messages. |
| [Askama](https://github.com/askama-rs/askama) · [htmx](https://htmx.org/) | Render the admin console on the server and update device and invite lists in place. |
| [rusqlite](https://github.com/rusqlite/rusqlite) · [SQLite](https://www.sqlite.org/) | Store registered devices, invitation codes and the station’s enrollment policy. |

<details>
<summary>Platform integration, security and development tools</summary>

- **Desktop integration** — `gpui_platform`, `objc` and `cocoa-foundation` integrate with native windows. The macOS app uses `tempfile` and `libc` to store the device key. Windows uses `windows-sys` for Credential Manager.
- **Identity and connections** — `argon2` verifies admin passwords, `blake3` hashes invitation codes, `getrandom` generates random identifiers and `rustls-pki-types` handles certificates.
- **Request handling** — `serde_json` encodes and decodes JSON, `futures-util` processes asynchronous streams and `anyhow` adds context to errors.
- **Development tools** — `resvg` renders SVG icons, `embed-resource` embeds the Windows application icon, and `raw-window-handle` supports the macOS window startup check.

</details>

[Rust dependency versions](Cargo.lock) · [Lucide icon license](apps/desktop/assets/icons/LICENSE) · [htmx license](apps/station/static/htmx.LICENSE)
