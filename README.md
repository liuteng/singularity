<p align="center">
  <img src="assets/logo.png" width="96" height="96" alt="">
</p>
<h1 align="center">Singularity</h1>
<p align="center"><strong>用 Claude Code 和 OpenAI 兼容客户端调用 Codex，切换设备无需改地址。</strong></p>
<p align="center">
  简体中文 · <a href="README.en.md">English</a>
</p>
<p align="center">
  <a href="https://github.com/liuteng/singularity/releases">下载</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="#连接另一台设备">跨设备共享</a> ·
  <a href="docs/README.md">使用指南</a> ·
  <a href="docs/bridge.md">API</a> ·
  <a href="apps/station/README.md">自建中转站</a> ·
  <a href="CONTRIBUTING.md">参与贡献</a>
</p>

Singularity 是用 Rust 和 GPUI 构建的桌面网关。客户端连接本机的一个端口，使用 OpenAI 或 Claude 接口调用 Codex。你可以直接使用本机的 Codex，也可以在应用里切换到已授权的远端设备。

<p align="center">
  <img src="docs/images/home.png" width="760" alt="macOS 上的我的 Codex 页面，显示 CLI、登录、网关、共享状态和两套接入地址">
  <br>
  <sub>macOS 首页示例使用模拟账号，网关监听默认端口 8787。</sub>
</p>

- **一个端口，两种协议**　支持 OpenAI Responses、Chat Completions、Claude Messages 和模型发现。
- **模型映射**　[9 组内置映射](docs/bridge.md#内置映射)将 Claude 名称与具体的 Codex 模型一一对应。可以修改目标或[添加自定义别名](docs/bridge.md#自定义别名)。
- **流式对话与工具调用**　常驻 Codex App Server 复用会话，支持 SSE、单轮多工具调用和结果回传。
- **跨网络共享**　按设备授权，Iroh 优先打洞直连，直连不可用时可走 Relay。切换节点只影响新请求。

## 下载与安装

在 [GitHub Releases](https://github.com/liuteng/singularity/releases) 的 **Assets** 中按文件名后缀选择免安装包，下载同一版本的 `SHA256SUMS.txt` 并[校验文件](docs/releasing.md#校验下载)。若尚无对应附件，可[从源码运行](CONTRIBUTING.md#从源码运行)。

| 平台 | 选择的 ZIP | 解压后运行 |
| --- | --- | --- |
| macOS 14+ · Apple Silicon / Intel | `*-macOS-Universal.zip` | 打开 `Singularity.app`，可移至「应用程序」 |
| Windows 11 x64 · 开发预览 | `*-Windows-x64.zip` | 完整解压后双击 `Singularity.exe` |

macOS 包采用临时签名，尚未公证。Windows 包未签名，[原生窗口与真实推理验收](docs/windows.md)仍待完成。

> [!IMPORTANT]
> macOS 默认允许同一私网网段的设备免密调用当前目标，Windows 默认只允许本机。局域网使用明文 HTTP，请勿将网关端口映射到公网。使用公共网络时，建议先设置[仅允许本机](docs/README.md#仅允许本机)。推理消耗提供端的额度。

## 快速开始

**只用本机**时无需加入中转站。登录 Codex 桌面版或[独立 CLI](https://github.com/openai/codex)，打开「我的 Codex → 启动诊断」，确认 App Server 运行中、账户已登录。能检测到[桌面版内置 CLI](docs/README.md#应用找不到-codex-cli-怎么办)时，无需另装 CLI。

**只调用远端**时，本机无需安装 Codex。先[连接另一台设备](#连接另一台设备)，再回到这里配置客户端。

打开「客户端接入」，复制对应的 **Base URL**，保留完整路径。客户端要求填写密钥时，用 `local` 占位，勿填真实 API 密钥。

| 客户端 | Base URL | 示例模型 ID |
| --- | --- | --- |
| OpenAI 兼容客户端、Codex | `http://127.0.0.1:8787/openai/v1` | `gpt-6.2-sol` |
| Claude Code、Claude Desktop | `http://127.0.0.1:8787/claude` | `claude-sonnet-5-6` |

**推理和令牌计数请求必须指定 `model`。** 从当前目标的模型目录选择一个 `data[].id`。表中的 ID 仅为示例。省略模型或使用 `default`、`codex`、`claude-codex` 会返回 HTTP 400。切换设备后请刷新列表。

用以下命令检查本机网关和当前目标的模型目录，不消耗推理额度。Windows PowerShell 请将 `curl` 换成 `curl.exe`。

~~~sh
curl -fsS http://127.0.0.1:8787/health
curl -fsS http://127.0.0.1:8787/openai/v1/models
curl -fsS http://127.0.0.1:8787/claude/v1/models
~~~

第一条返回 `{"status":"ok"}` 只说明本机 HTTP 网关已启动。后两条查询当前目标的模型，返回的 `data` 数组可能[为空](docs/README.md#模型列表为空怎么办)。用其中一个模型新建对话，发送「只回复 OK」即可验证推理，这一步会使用提供端额度。

接下来可[配置 Claude Code](docs/bridge.md#claude-code-和-claude-desktop)、[配置 Codex](docs/bridge.md#openai-和-codex)，或[发送第一条流式请求](docs/bridge.md#流式请求示例)。

## 连接另一台设备

以笔记本调用台式机上的 Codex 为例。台式机负责授权，笔记本负责选择请求目标。

1. **两台电脑**打开「中转站」，加入同一站点。默认需要邀请码。管理员关闭邀请码要求后，点「直接加入」即可。自建站只需填站点地址，应用自动获取公钥。
2. **台式机**在「中转站 → 同站设备」找到笔记本，在「对方访问本机」列点「允许访问本机」，再点该行下方的「确认授权」。
3. **笔记本**在同一页面找到台式机。等「本机访问对方」显示「已授权」，点「使用此设备 → 确认切换」。看到「使用中」后，客户端继续使用笔记本的本机地址。建议新建对话，避免发送旧历史。

<p align="center">
  <img src="docs/images/station.png" width="760" alt="中转站的同站设备列表，分别显示对方访问本机和本机访问对方的授权状态，可直接撤销访问或切换请求目标">
  <br>
  <sub>示例中，工作室 Mac mini 是当前目标。本机可以调用 Windows 笔记本上的 Codex，笔记本没有反向访问权限。</sub>
</p>

应用重启后会自动重连，无需再填邀请码。macOS 从钥匙串版首次升级时会生成新设备 ID。请按[设备 ID 变化后的处理步骤](docs/sharing.md#设备-id-变化后怎么办)重新加入、授权并在调用端重新选择目标。

[验证远端调用](docs/sharing.md#验证远端调用) · [已授权仍返回 503](docs/bridge.md#排查-http-503) · [局域网接入](docs/sharing.md#局域网接入) · [网络与数据边界](SECURITY.md)

## 文档与贡献

| 想做什么 | 入口 |
| --- | --- |
| 设置网关、排查错误 | [使用指南](docs/README.md) · [常见问题](docs/README.md#常见问题) |
| 配置模型与工具、管理设备 | [接口与模型映射](docs/bridge.md) · [跨设备共享](docs/sharing.md) |
| 理解路由、会话和设备身份 | [架构与数据目录](docs/design.md) |
| 部署 Ubuntu 中转站及 Iroh Relay | [自建中转站](apps/station/README.md) |
| 运行测试或制作免安装包 | [贡献指南](CONTRIBUTING.md) · [构建与发布](docs/releasing.md) |

欢迎通过 [Issues](https://github.com/liuteng/singularity/issues) 反馈问题和建议。涉及凭据或授权的问题，请按[安全说明](SECURITY.md#报告安全问题)私下报告。

Singularity 采用 [MIT 许可证](LICENSE)。

## 开源依赖

Singularity 在提供推理的电脑上调用桌面版内置或独立安装的 [Codex CLI](https://github.com/openai/codex)，启动 `codex app-server --stdio`，通过 JSON-RPC 复用会话并接收流式回复。

| 开源项目 | 在 Singularity 中的用途 |
| --- | --- |
| [GPUI](https://crates.io/crates/gpui) · [Lucide](https://lucide.dev/) | GPUI 构建桌面窗口和交互界面，Lucide 提供图标。 |
| [Tokio](https://github.com/tokio-rs/tokio) · [Axum](https://github.com/tokio-rs/axum) | 处理并发请求，通过 SSE 向客户端实时发送模型回复和工具调用。 |
| [Iroh](https://github.com/n0-computer/iroh) · [Iroh Relay](https://crates.io/crates/iroh-relay) | 在设备间建立 QUIC 连接，优先打洞直连，失败时回退到中继。 |
| [Reqwest](https://github.com/seanmonstar/reqwest) · [Serde](https://github.com/serde-rs/serde) | 通过 HTTPS 获取中转站配置，解析配置和接口消息。 |
| [Askama](https://github.com/askama-rs/askama) · [htmx](https://htmx.org/) | 在服务端渲染管理后台，局部刷新设备和邀请码列表。 |
| [rusqlite](https://github.com/rusqlite/rusqlite) · [SQLite](https://www.sqlite.org/) | 保存中转站的设备、邀请码和加入策略。 |

<details>
<summary>平台适配、安全与开发工具</summary>

- **桌面与系统集成**　`gpui_platform`、`objc` 和 `cocoa-foundation` 对接原生窗口。macOS 使用 `tempfile` 和 `libc` 保存设备私钥，Windows 使用 `windows-sys` 访问凭据管理器。
- **身份与连接**　`argon2` 校验管理员密码，`blake3` 计算邀请码摘要，`getrandom` 生成随机标识，`rustls-pki-types` 处理证书。
- **请求处理**　`serde_json` 编解码 JSON，`futures-util` 处理异步流，`anyhow` 为错误补充上下文。
- **开发工具**　`resvg` 渲染 SVG 图标，`embed-resource` 将图标嵌入 Windows 可执行文件，`raw-window-handle` 用于 macOS 窗口启动检查。

</details>

[Rust 依赖版本](Cargo.lock) · [Lucide 图标许可](apps/desktop/assets/icons/LICENSE) · [htmx 许可](apps/station/static/htmx.LICENSE)
