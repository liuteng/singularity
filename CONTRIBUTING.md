# 参与 Singularity 开发

[项目首页](README.md) · [使用指南](docs/README.md) · [架构](docs/design.md) · [安全报告](SECURITY.md) · [English](#contributing)

修正文档、提供最小复现、补充测试和提交代码都能帮助项目。涉及设备授权、网关访问范围或凭据的问题，请先阅读[安全说明](SECURITY.md)。

## 反馈问题

先查看[常见问题](docs/README.md#常见问题)和[现有 Issues](https://github.com/liuteng/singularity/issues)。如果仍能复现，请说明以下内容。

- 应用版本或提交号、操作系统和 CPU 架构。使用预览包时注明包名。
- 客户端名称、接口路径、目标是本机还是远端，以及页面显示的连接路径。
- 最短操作步骤、预期结果、实际结果。HTTP 问题附状态码和已脱敏的错误摘要。

请用虚构提示和测试设备替换真实内容。不要贴邀请码、API 密钥、Cookie、设备私钥、真实站点地址、完整会话、用户目录或管理员配置。安全问题请[私下报告](SECURITY.md#报告安全问题)。

## 从源码运行

仓库使用一个 Cargo 工作区，版本来自根目录 [Cargo.toml](Cargo.toml)。准备 Git、Rust stable 和 Python 3.9+。桌面端在 macOS 使用完整 Xcode，在 Windows 使用 MSVC 和 Windows SDK。Linux 可构建中转站和共享库。

~~~sh
git clone https://github.com/liuteng/singularity.git
cd singularity
~~~

### macOS

从源码启动会使用当前用户的应用配置。先退出占用同一数据目录的实例，并检查[局域网默认设置](docs/README.md#仅允许本机)。在 macOS 14 或更高版本运行以下命令。

~~~sh
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
cargo run --locked -p singularity-desktop
~~~

只想检查界面时，可用临时目录和模拟推理。此模式不会登记设备，关闭窗口后请用 `⌘Q` 退出。若端口已占用，可换用其他空闲端口。

~~~sh
demo_dir="$(mktemp -d)"
printf off > "$demo_dir/lan"
SG_DIR="$demo_dir" SG_DEMO=1 SG_LOOPBACK=1 PORT=18787 cargo run --locked -p singularity-desktop
~~~

### Windows 与 Linux

Windows 11 x64 请按[原生构建与窗口验收](docs/windows.md)准备环境，运行 `.\scripts\verify-windows.ps1`。默认使用模拟推理。

Linux 可先执行 `cargo build --locked -p singularity-station`。运行回归测试无需配置公网服务器。自建实例请阅读[部署与维护](apps/station/README.md)。

## 找到相关代码

| 变更范围 | 入口 | 优先验证 |
| --- | --- | --- |
| 桌面交互、模型设置、菜单栏 | [apps/desktop](apps/desktop/src) | [窗口与启动](docs/design.md#开发验证) |
| 注册、审批、站点后台 | [apps/station](apps/station/src) | [登记](tests/enrollment_test.py)、[后台](tests/console_test.py) |
| 模型映射、会话和工具 | [crates/bridge](crates/bridge/src) | [模拟 Codex](tests/bridge-smoke.py) |
| HTTP 路由、设备发现与权限 | [gateway](crates/gateway/src)、[p2p](crates/p2p/src) | [节点互访](tests/integration.py) |
| 进程与平台差异 | [platform](crates/platform/src)、[桌面适配](apps/desktop/src/platform) | 目标系统上的启动和路径检查 |
| 免安装包与流水线 | [scripts](scripts)、[GitHub Actions](.github/workflows/build.yml) | [打包测试](tests/test_release.py)、[双平台发布](docs/releasing.md) |

## 运行检查

在仓库根目录运行。首次构建会下载依赖。测试需要空闲的本地 TCP 和 UDP 端口，默认使用临时身份与模拟推理。

~~~sh
rustup component add rustfmt clippy
cargo fmt --all -- --check
./scripts/check.sh
~~~

macOS 还可运行 `cargo clippy --locked --workspace --all-targets -- -D warnings`。Linux 的检查脚本跳过桌面包。只改文档或打包逻辑时，可用以下命令检查本地链接、标题锚点、图片路径和压缩包结构。

~~~sh
python3 -m unittest discover -s tests -p 'test_*.py'
~~~

可选验证包括[本机 Relay 联调](apps/station/README.md#测试)、[macOS 窗口恢复](docs/design.md#开发验证)和[真实客户端测试](docs/bridge.md#验证)。真实测试会消耗提供端额度，请先确认目标设备和授权范围。

## 提交改动

1. 从最新的 `main` 创建主题分支，尽量让每个 PR 解决一个具体问题。
2. 修复缺陷时，附最小复现或回归用例。改动地址、默认设置、访问权限或界面文案时，同步检查[中文首页](README.md)、[英文首页](README.en.md)和相关指南。
3. 在 PR 中说明用户会看到的变化、验证过的平台和未覆盖的场景。界面变化可附使用演示数据的截图。只改文档时，请检查链接、锚点、示例命令和默认值。
4. 提交前查看差异，排除本机数据、密钥、打包产物和部署配置。构建和发布请参阅[维护者指南](docs/releasing.md)。

## Contributing

Use the [English quick start](README.en.md#quick-start) to reproduce a problem. Include your app version, OS, CPU, client, request path, selected provider and a sanitized example. For sensitive issues, follow [private reporting](SECURITY.md#reporting-a-security-issue).

Build the desktop app on macOS with Xcode and stable Rust. Run `./scripts/check.sh` on macOS or Linux with Python 3.9+ for isolated tests. On Windows, use `.\scripts\verify-windows.ps1`. Describe the change, tested platforms and remaining gaps in your pull request. Keep both README files in sync when changing user-facing behavior.
