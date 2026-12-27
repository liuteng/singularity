Singularity 将 Codex 接入 OpenAI 兼容客户端和 Claude Code。客户端始终使用本机地址，可在应用里切换到另一台已授权的设备。

- 同一个端口提供 OpenAI Responses、Chat Completions 和 Claude Messages，支持模型发现、自定义映射、流式回复和多工具调用。
- 通过邀请码加入中转站，按设备授权。优先 P2P 直连，直连不可用时通过 Iroh Relay 转发。

### 下载与使用

| 平台 | 下载文件后缀 | 使用方式 |
| --- | --- | --- |
| macOS 14+ · Apple Silicon / Intel | `-macOS-Universal.zip` | 解压打开 `Singularity.app`。采用临时签名，未经公证 |
| Windows 11 x64 · 开发预览 | `-Windows-x64.zip` | 完整解压后运行 `Singularity.exe`。未签名，真机窗口和真实推理仍待验收 |

下载同版本的 `SHA256SUMS.txt` [校验压缩包](https://github.com/liuteng/singularity/blob/HEAD/docs/releasing.md#校验下载)。在提供推理的电脑上登录 Codex，在「客户端接入」复制地址，从模型列表选择具体 ID。推理使用提供端额度。

> **网络提示**　macOS 默认允许同一私网网段免密调用当前目标，Windows 默认仅本机。可在「设置 → API 接入」关闭局域网访问。请勿将网关端口暴露到公网。

[快速开始](https://github.com/liuteng/singularity#快速开始) · [English quick start](https://github.com/liuteng/singularity/blob/HEAD/README.en.md#quick-start) · [跨设备共享](https://github.com/liuteng/singularity/blob/HEAD/docs/sharing.md)
