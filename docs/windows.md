# Windows 11 x64 使用与开发验证

[使用指南](README.md) · [接口接入](bridge.md) · [跨设备共享](sharing.md) · [免安装包发布](releasing.md)

目前面向 Windows 11 x64。已在 macOS 通过 MSVC 目标的交叉检查，Windows 原生编译、GPUI 窗口和真实推理尚待验证。服务端继续部署在 Ubuntu，客户端与 macOS 共用 GPUI 页面、Iroh 协议、HTTP 网关和 Codex JSON-RPC 桥接。当前没有 Windows 托盘，关闭最后一个窗口会退出进程。

## 使用免安装包

在 [Releases](https://github.com/liuteng/singularity/releases) 中查找文件名以 `-Windows-x64.zip` 结尾的附件。暂无附件时可[从源码编译](#在-windows-上原生编译)。按 [下载校验](releasing.md#校验下载) 核对摘要，完整解压后双击 `Singularity.exe`。使用本机推理时，先登录 Codex 桌面版或独立 CLI。仅调用远端时，可直接到「中转站 → 同站设备」[确认授权并选择设备](sharing.md#看懂同站设备列表)。移走或删除程序目录不会清除凭据和设置。

在「客户端接入」复制地址。默认监听端口为 8787，可在 PowerShell 验证。预期分别得到 `{"status":"ok"}` 和包含 `data` 的模型列表。以下命令不会发起推理。连接时从对应列表中选择一个具体 ID，每次推理和令牌计数请求都要填写 `model`。

~~~powershell
curl.exe --noproxy "*" --max-time 5 -sS -i http://127.0.0.1:8787/health
curl.exe --noproxy "*" --max-time 25 -sS -i http://127.0.0.1:8787/openai/v1/models
curl.exe --noproxy "*" --max-time 25 -sS -i http://127.0.0.1:8787/claude/v1/models
~~~

若健康检查成功，模型查询却返回 HTTP 503 和 `Selected node offline`，请在 Windows 的「中转站」核对当前目标与提供端的设备 ID。若提供端已更换身份，请[重新选择新设备](sharing.md#设备-id-变化后怎么办)。其他 503 可按[错误正文](bridge.md#排查-http-503)排查。

文件名以 `-preview.zip` 结尾的交叉编译包只用于开发验证。请完整解压，按包内的 `README.txt` 操作。GitHub Releases 使用 Windows 原生 MSVC 构建的免安装包。

## 找不到 Codex CLI

在本机提供推理时，`%USERPROFILE%\.codex\config.toml` 只能说明配置文件存在。Singularity 还需要能启动 App Server 的原生 `codex.exe`。

只安装了桌面版时，请先用同一个 Windows 用户打开桌面版并登录，再打开「我的 Codex → 启动诊断」点「重新检测」。下方命令可以检查 Microsoft Store 安装包、桌面版释放的运行文件、终端命令和手动指定的路径。即使 `where.exe` 没有输出，内置 CLI 也可能可用。

~~~powershell
Get-AppxPackage | Where-Object { $_.Name -in 'OpenAI.Codex','OpenAI.ChatGPT-Desktop' } | Select-Object Name,InstallLocation
Get-ChildItem "$env:LOCALAPPDATA\OpenAI\Codex\bin\*\codex.exe" -ErrorAction SilentlyContinue
Get-Command codex.exe -All -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
where.exe codex
$env:LOCAL_CODEX_BIN
~~~

如果系统限制直接执行安装包内的程序，Singularity 会尝试其他可用路径。仍无法启动时，可安装独立的 Windows CLI。如果只找到 `codex.cmd` 或 `codex.ps1`，请检查 [npm 安装目录](#平台差异)中是否有原生程序。`LOCAL_CODEX_BIN` 一旦设置就会替代自动查找。路径已失效时，可在当前 PowerShell 窗口运行 `Remove-Item Env:LOCAL_CODEX_BIN -ErrorAction SilentlyContinue`，再从该窗口启动应用。

已知程序位置时，退出 Singularity，在解压目录执行以下命令，把示例路径替换为实际绝对路径。启动后在「我的 Codex → 启动诊断」核对登录和 App Server 状态。

~~~powershell
$env:LOCAL_CODEX_BIN = 'C:\Tools\Codex\codex.exe'
& $env:LOCAL_CODEX_BIN --version
.\Singularity.exe
~~~

## 在 Windows 上原生编译

使用 Rust stable MSVC、Visual Studio C++ Build Tools、Windows SDK 与 Python 3.9+。在仓库根目录用 PowerShell 执行。Release 模式下 GPUI 的 Direct3D 渲染器要在编译时使用 `fxc.exe`，如果 SDK 不在默认路径，可以将 `GPUI_FXC_PATH` 指向其完整路径。

~~~powershell
rustup target add x86_64-pc-windows-msvc
.\scripts\package-windows.ps1
~~~

脚本使用锁文件，先运行桌面测试，再编译 Release。它会创建 ZIP、检查 PE 架构，再从解压出的 `Singularity.exe` 读取资源组 1 的大小图标并运行 `--version`。通过后将 ZIP 写入 `target\dist\`。可加 `-TestWindow` 检查解压后的图形窗口。

只需编译时可运行 `.\scripts\verify-windows.ps1 -BuildOnly`，默认输出为 `target\x86_64-pc-windows-msvc\release\singularity-desktop.exe`。仅执行 `cargo check` 无法验证链接、着色器、窗口渲染或子进程。

## 窗口与推理验收

在已登录的桌面会话中运行。默认使用模拟推理，创建临时用户数据目录，选择空闲端口，检查窗口标题、响应状态、监听进程、健康检查及两套模型目录，并在结束后关闭测试进程。另需目视检查中文、缩放与窗口内容，确认资源管理器、任务栏和窗口显示 Singularity 图标。已有的 Singularity 用户目录不会被用作测试目录。

~~~powershell
.\scripts\verify-windows.ps1
~~~

验证内置 CLI 时，请在仅安装 Codex 桌面版的 Windows 环境登录，清除手动路径覆盖后启动 Singularity。在「我的 Codex → 启动诊断」确认运行路径、App Server 和登录状态。打开「中转站」核对两个方向的授权状态，参见[跨设备验证](sharing.md#从笔记本调用台式机)。

脚本的 Live 模式会消耗一次订阅请求，检查常驻 App Server 子进程、算术结果 852 和 SSE 结束标记。测试不会复制或上传账号凭据。

~~~powershell
.\scripts\verify-windows.ps1 -Live
~~~

使用免安装包时，请在解压目录运行随包附带的验证脚本。第一条使用模拟推理，第二条需要登录本机 Codex 并消耗一次请求。

~~~powershell
.\verify-windows.ps1 -Executable .\Singularity.exe
.\verify-windows.ps1 -Executable .\Singularity.exe -Live
~~~

## 平台差异

- 设备身份保存在 Windows 凭据管理器中。设置使用 `%LOCALAPPDATA%\Singularity`，依赖 Windows 用户目录继承的 ACL。自定义 `SG_DIR` 时请选择只对当前用户开放的目录。
- `LOCAL_CODEX_BIN` 只接受原生 `.exe` 绝对路径。自动检测依次查找 `PATH`、桌面版的 `%LOCALAPPDATA%\OpenAI\Codex\bin\<运行目录>`、当前用户的 MSIX 安装包、常见 Programs 目录、用户 `.local\bin` 和 npm 安装目录。直接启动 npm 包中的原生程序，不执行 `.cmd` 或 `.ps1` 脚本。支持 `CODEX_HOME`，尚未接入 WSL。
- HTTP 默认端口为 8787。Windows 预览版在应用层默认拒绝非本机请求，套接字仍监听所有 IPv4 地址。开启局域网前请检查网络及防火墙。网卡枚举仅纳入有私网 IPv4 地址的以太网或 Wi-Fi 类型接口，虚拟网卡也可能报告这两种类型。
- 服务器和 Relay 不需要因 Windows 客户端单独升级。真机验收还应覆盖凭据管理器读写、加入退出、跨平台 P2P 和中继回退。
