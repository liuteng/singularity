# Singularity 使用指南

[项目首页](../README.md) · [English quick start](../README.en.md#quick-start) · [常见问题](#常见问题) · [API 与模型](bridge.md) · [跨设备共享](sharing.md) · [安全说明](../SECURITY.md)

## 选择使用方式

| 我要做什么 | 哪台电脑要登录 Codex | 从哪里开始 |
| --- | --- | --- |
| 在本机使用 Claude Code 或 OpenAI 客户端 | 本机 | [首次启动](#首次启动) |
| 让同一私网中的客户端调用网关 | 当前目标设备 | [局域网接入](sharing.md#局域网接入) |
| 从异地调用另一台电脑上的 Codex | 提供推理的电脑 | [加入站点并授权](sharing.md#加入同一个站点) |
| 让团队使用自己的站点和邀请码 | 各提供端 | [Ubuntu 部署指南](../apps/station/README.md) |

已有设备连接异常时，先看[重启与自动重连](sharing.md#重启与自动重连)、[HTTP 503](bridge.md#排查-http-503)或[模型列表为空](#模型列表为空怎么办)。

## 仅允许本机

macOS 首次启动默认开放同一私网网段的免密访问，Windows 默认关闭。如果想让 Mac 从第一次运行起就只接受本机 HTTP 请求，请先在终端执行以下命令。它会写入默认数据目录的局域网偏好。

~~~sh
dir="$HOME/Library/Application Support/Singularity"
mkdir -p -m 700 "$dir"
printf off > "$dir/lan"
~~~

已经运行时，打开「设置 → API 接入」，点「关闭局域网」，确认显示「仅本机免密」。如需同时停止其他站内设备访问本机 Codex，还要在「中转站」点「暂停站内共享」。这会清空站内授权。

## 首次启动

1. [下载并校验免安装包](releasing.md#校验下载)，或[从源码运行](../CONTRIBUTING.md#从源码运行)。解压后打开应用。请妥善保管[应用数据目录和设备身份](design.md#设备状态与数据目录)。
2. 在提供推理的电脑上登录 Codex 桌面版或[独立 CLI](https://github.com/openai/codex)。打开「我的 Codex → 启动诊断」，确认 CLI 路径、App Server 和登录状态。只连接远端时，先[选择已授权的设备](sharing.md#从笔记本调用台式机)。
3. 打开「客户端接入」，选择「OpenAI 兼容」或「Claude Code」，用「复制」获取 Base URL。用「复制配置」获取终端配置和模型查询命令。从返回的 `data[].id` 中选择一个具体模型。客户端要求填写密钥时可用 `local` 占位。
4. 按下表逐项验证。默认端口为 `8787`，若已更改，以应用显示为准。实际推理会使用当前提供端的额度。

| 检查 | 预期结果 | 能确认什么 |
| --- | --- | --- |
| 执行 `curl -fsS http://127.0.0.1:8787/health` | `{"status":"ok"}` | HTTP 网关已启动 |
| 运行[快速开始](../README.md#快速开始)中的两条模型查询命令 | `data` 是数组，可能[为空](#模型列表为空怎么办) | 当前目标能响应目录查询 |
| 新建对话发送「只回复 OK」或运行[流式示例](bridge.md#流式请求示例) | 收到模型回复 | 提供端能完成推理 |

模型目录来自提供端的缓存。即使目录有返回，登录、额度和具体模型权限仍可能影响推理。发送消息前请显式填写 `model`。如需更改 Claude 映射，请在**提供端**打开[模型映射](bridge.md#模型映射)。

在 macOS 上关闭窗口后，网关仍可运行。可从菜单栏重新打开窗口，按 `⌘Q` 完全退出。Windows 预览版关闭最后一个窗口时退出。

## 常见问题

### 网关超时怎么办？

先在运行 Singularity 的电脑上检查本机网关。HTTP 网关和中转站身份加载相互独立。若改过端口，请替换下方的 `8787`。Windows PowerShell 请用 `curl.exe`。

~~~sh
curl --noproxy "*" --max-time 5 -fsS http://127.0.0.1:8787/health
~~~

- **连接被拒绝**，先确认应用已启动，再核对「客户端接入」里的端口。
- **连接超时**，请核对端口对应的进程，检查应用是否仍在启动。若只有客户端超时，检查代理是否绕过了 `127.0.0.1`。
- **返回 `{"status":"ok"}`**，本机网关已就绪。若只有远端请求失败，请按[远端调用检查步骤](sharing.md#验证远端调用)分别检查两台电脑。

### macOS 无法加载设备身份怎么办？

打开「中转站」。若提示无法读写设备身份，在终端检查文件属性。以下命令显示路径和文件属性，不读取私钥内容。使用自定义 `SG_DIR` 时，请替换目录路径。

~~~sh
dir="$HOME/Library/Application Support/Singularity"
stat -f '%N  mode=%Lp  owner=%Su  links=%l  bytes=%z' "$dir" "$dir/identity"
~~~

目录应属于当前用户，权限为 `700`。`identity` 应是同一用户的普通文件，权限为 `600`、链接数为 1、大小为 32 字节。不要使用软链接、复制其他电脑的私钥或删除文件来重试。修复权限或恢复本机原文件后，在「中转站」点「重试连接」。若已选远端，可先点「切回本机」使用本机 Codex。

从钥匙串版首次升级时，应用不会读取旧私钥。出现「已生成新的设备身份」请按[设备 ID 变化后的处理步骤](sharing.md#设备-id-变化后怎么办)操作。正常重启会使用同一文件[自动重连](sharing.md#重启与自动重连)。

### 端口被占用怎么办？

先确认是否已有 Singularity 在运行，包括 macOS 菜单栏中的实例。释放端口后点「重试」，或点「尝试 18787」。换端口后，请从「客户端接入」重新复制地址。切换模型或设备无需改端口。

### 应用找不到 Codex CLI 怎么办？

先在提供端启动 Codex 桌面版并登录，再回到「我的 Codex → 启动诊断」点「重新检测」。看到 App Server「运行中」和 ChatGPT 账户「已登录」即可使用。终端里找不到 `codex` 命令时，Singularity 仍可直接调用内置 CLI。

<p align="center">
  <img src="images/diagnostics.png" width="760" alt="启动诊断显示 macOS 桌面版内置 CLI 路径、App Server 运行中和账户已登录">
  <br>
  <sub>macOS 示例。实际路径和版本取决于本机安装，检测不会发起推理请求。</sub>
</p>

- **自动查找**依次检查应用收到的 `PATH`、桌面版内置 CLI 和常见安装目录。某个程序无法启动或初始化 App Server 时会继续查找。已成功启动但提示「需要登录」时，请在对应账号下完成登录。
- **macOS** 会检查 `/Applications` 和 `~/Applications` 中的 `ChatGPT.app`、`Codex.app`。从 Finder 启动时，应用收到的 `PATH` 可能与终端不同。
- **手动指定** `LOCAL_CODEX_BIN` 会固定使用该绝对路径。设置错误时请移除变量并重启应用，恢复自动查找。

如果另装了 CLI，想让 Mac 上的 Singularity 使用终端找到的版本，可完全退出应用后运行以下命令。示例假设 Singularity 已放入「应用程序」。

~~~sh
codex_bin="$(command -v codex)" && test -x "$codex_bin" &&
  LOCAL_CODEX_BIN="$codex_bin" /Applications/Singularity.app/Contents/MacOS/Singularity
~~~

Windows 需要原生 `codex.exe`。参见 [Windows 上定位 Codex CLI](windows.md#找不到-codex-cli)。

### 模型发现失败或提示没有可用模型怎么办？

1. 对照[接入地址](bridge.md#地址与认证)核对路径。OpenAI 以 `/openai/v1` 结尾，Claude 以 `/claude` 结尾。客户端自动追加的路径无需手填。
2. 如果健康检查成功，分别查询两个模型目录。仅 Claude 目录异常时，在提供端检查别名的目标是否仍出现在 OpenAI 目录。
3. 如果返回 403，先看请求来自本机、同网段还是站内设备，按[状态码排错](bridge.md#排错)。局域网访问和站内授权独立控制。

### 模型列表为空怎么办？

当目录请求返回 HTTP 200 和 `data: []` 时，当前目标没有可公开列出的模型或映射。空列表无法发起推理，网关不会自动选择模型。

1. **调用端**打开「中转站」，检查「当前请求目标」。点「使用此设备」后还要在该设备下方点「确认切换」。[切换完成](sharing.md#从笔记本调用台式机)后重新查询。
2. **提供端**检查「我的 Codex → 启动诊断」中的登录和 App Server 状态。网关读取提供端 `CODEX_HOME` 下的 `models_cache.json`，默认目录为用户主目录下的 `.codex`。缓存缺失、无法解析或没有 `visibility` 为 `list` 的有效模型时，OpenAI 目录会为空。如果仅 Claude 目录为空，在提供端检查[映射目标](bridge.md#模型映射)是否可用。
3. **客户端**若网关已返回多个 ID，但下拉框未更新，先查看「请求记录」里有没有模型查询。有些客户端使用自己的模型列表。支持手动配置时，将 `model` 设为对应目录返回的具体 ID。若曾配置 `codex`、`claude-codex` 或 `default`，请替换为[可用的模型 ID](bridge.md#模型发现)。

### 能看见另一台设备，为什么无法调用？

在**发起请求的电脑**打开「中转站」，先看「当前请求目标」，再找到提供端对应的设备行。

| 看到的状态 | 下一步 |
| --- | --- |
| 「本机访问对方」未授权或 HTTP 403 | 请提供端[授权这台电脑](sharing.md#从笔记本调用台式机)。「对方访问本机」只控制反向访问 |
| 已授权，按钮仍是「使用此设备」 | 点「使用此设备 → 确认切换」，看到「使用中」后刷新模型列表 |
| 已选中，显示「待请求」 | [查询模型目录](sharing.md#验证远端调用)后再看[连接路径](sharing.md#确认连接路径) |
| 新设备在线，当前目标却显示「离线」 | 核对[新旧设备 ID](sharing.md#设备-id-变化后怎么办)，手动选择新记录 |
| HTTP 503 | 查看响应中的 `error.message`，按[错误正文](bridge.md#排查-http-503)检查调用端或提供端 |

### 如何反馈问题？

请在发起请求的电脑上查看「请求记录」。它显示本机 HTTP 网关最近 30 条标准接口请求的状态和响应头耗时。经 Iroh 到达提供端的请求不会出现在提供端的 HTTP 记录中。请提供系统、应用版本、接口路径、状态码和最小复现步骤，按[贡献指南](../CONTRIBUTING.md#反馈问题)去除敏感信息。安全问题请[私下报告](../SECURITY.md#报告安全问题)。

## 深入阅读

[接口、会话和工具](bridge.md) · [站点管理与 Relay](../apps/station/README.md) · [架构与运行机制](design.md) · [Windows 验收](windows.md) · [打包与发布](releasing.md) · [开发与测试](../CONTRIBUTING.md)
