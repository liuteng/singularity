# 安全与隐私

[项目首页](README.md) · [共享与撤权](docs/sharing.md) · [数据目录](docs/design.md#设备状态与数据目录) · [English](#reporting-a-security-issue)

## 报告安全问题

发现未经授权的模型调用、设备身份泄露、越权管理或会话串用时，请避免把复现细节发到公开 Issue、PR 或讨论中。

1. 在仓库的 **Security** 页面查找 **Report a vulnerability**。若该入口可见，请按 [GitHub 私密报告流程](https://docs.github.com/en/code-security/how-tos/report-and-fix-vulnerabilities/report-privately)提交。
2. 若入口不可见，请在 [Issues](https://github.com/liuteng/singularity/issues) 中仅请求维护者提供私密联系方式，不要附漏洞描述、复现内容或附件。
3. 在私密渠道中提供版本或提交号、平台、受影响功能、影响范围和使用测试数据的最小复现。请移除真实密钥、邀请码、Cookie、设备地址和对话内容。

仅在自己控制或获明确授权的环境中验证。可用[本机隔离测试](CONTRIBUTING.md#运行检查)复现设备间行为。

## 谁能使用哪台设备

| 边界 | 默认行为 | 如何收回访问 |
| --- | --- | --- |
| 本机桌面网关 | 本机进程可免密调用当前目标。客户端占位符 `local` 不提供身份验证 | 完全退出应用 |
| 局域网 HTTP | macOS 默认开放同一私网网段，Windows 默认关闭。请求以明文传输，可使用网关选择的远端目标 | 「设置 → 关闭局域网」或[首次启动前关闭](docs/README.md#仅允许本机) |
| 中转站成员 | 默认需要邀请码。成员可看到在线设备和网络地址。开放加入时，知道地址的人可以自行登记 | 管理员先恢复邀请码要求，再移除不应保留的设备 |
| 站内模型共享 | 新设备默认未获授权。提供端按设备逐一授权，双向访问需要分别授权 | 在「中转站 → 同站设备」点「撤销访问」撤销单台设备，或点「暂停站内共享」清空全部站内授权 |
| 独立命令行节点 | 回环网关使用 `token`，管理面板使用单独的 `admin` | 停止该节点并检查其私有数据目录 |

只向可信设备共享自己有权提供的服务。不要将桌面网关端口映射到公网。即使做了站内授权，也要单独检查两端的局域网开关。撤权前已提交的请求可能已经消耗额度。

## 请求与设备数据

- 推理请求会交给选定的提供端及其配置的 Codex 服务。输入、历史、附件和工具结果可能包含敏感内容。切换目标后建议新建对话。是否执行工具由调用端决定。
- 站点管理成员、设备目录和 Relay 准入。设备优先直连，使用中继时数据经 Relay 转发。站点地址或身份变化时，先向管理员确认。
- 桌面「请求记录」仅在内存中保留最近 30 条标准接口的状态和响应头耗时。客户端、Codex 和自建反向代理各有自己的日志与保留设置。
- macOS 的 `identity` 是未加密的设备私钥文件，权限为 `0600`。同一用户权限下的程序可能读取它。请勿分享、跨设备同步或提交到仓库。Windows 桌面端使用凭据管理器。详见[设备身份与存储位置](docs/design.md#设备状态与数据目录)。
- 站点和独立命令行节点使用各自的私有目录。站点数据库包含有效邀请码明文，请限制数据库及备份的访问权限。

## 设备丢失或凭据泄露

- **设备或私钥失控**时，请相关提供端撤销对旧 ID 的授权，必要时暂停站内共享。请管理员检查加入策略并[移除旧成员](apps/station/README.md#清理旧设备)。确认新设备使用新的私钥和 ID 后，再[登记并授权](docs/sharing.md#设备-id-变化后怎么办)。仅退出再加入会沿用原私钥。
- **邀请码泄露**时，撤销该码并核对已登记成员。撤销邀请码不会移除已登记设备。若允许直接加入，请同时检查站点加入策略。
- **发现异常调用**时，可先完全退出提供端应用，再核查站内授权和两端的局域网设置。两个入口分别控制访问。

## Reporting a security issue

Keep sensitive details out of public issues and pull requests. Use **Security → Report a vulnerability** if available. Otherwise, open an [issue](https://github.com/liuteng/singularity/issues) asking only for a private contact method. Share the affected version, platform, impact and a minimal reproduction with synthetic data privately.

Keep the macOS device key (`identity`) private. If it is compromised, revoke access for the old ID, remove it from the station and use a fresh identity before granting access again. Leaving and rejoining preserves the existing key.

The desktop gateway has no password. LAN access is enabled by default on macOS and disabled by default on Windows. A LAN client can reach the selected remote provider through this gateway. Disable LAN access separately from station sharing. Never expose the gateway to the public internet. Model requests use the selected provider’s account and may include previous messages, files and tool results.
