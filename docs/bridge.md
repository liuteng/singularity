# API 接入、模型映射与排错

[使用指南](README.md) · [共享设备](sharing.md) · [架构](design.md) · [独立命令行节点](../apps/station/README.md#独立命令行节点)

## 地址与认证

应用的「客户端接入」提供可复制的配置。表中 GET 和 POST 列都是相对路径，直接拼接到 Base URL 即是完整 URL。两种协议共用同一个端口和当前目标。每次 POST 都必须传入具体的 `model`，包括续聊、工具结果回传和令牌计数。下文中的模型 ID 是示例，使用前请先查询当前目标的模型列表。

| 协议 | Base URL | GET | POST |
| --- | --- | --- | --- |
| OpenAI | `http://127.0.0.1:8787/openai/v1` | `/models`、`/models/{id}` | `/responses`、`/chat/completions` |
| Claude | `http://127.0.0.1:8787/claude` | `/v1/models`、`/v1/models/{id}` | `/v1/messages`、`/v1/messages/count_tokens` |

- **桌面网关**允许本机和已启用的同网段客户端免密访问。密钥栏必填时用 `local` 占位。请勿填入真实 API 密钥。局域网接入请[复制网卡地址](sharing.md#局域网接入)。
- **独立命令行节点**使用自身的 `token`，模型请求需携带 `Authorization: Bearer <token>` 或 `x-api-key`。管理面板使用单独的 `admin`。
- **健康检查**固定为 `GET /health`，与协议前缀无关。例子使用 macOS 的终端语法。Windows 可在「客户端接入」复制终端配置，单行查询用 `curl.exe`。

### OpenAI 和 Codex

~~~sh
curl -fsS http://127.0.0.1:8787/openai/v1/models
~~~

使用环境变量配置 OpenAI 兼容客户端时，把 `OPENAI_BASE_URL` 设为 `http://127.0.0.1:8787/openai/v1`，把 `OPENAI_API_KEY` 设为 `local`。只对调用端设置这些变量。

用 Codex CLI 作为客户端时，将下方配置保存为**单独目录**里的 `config.toml`，例如 `~/.codex-singularity/config.toml`。启动调用端时运行 `CODEX_HOME="$HOME/.codex-singularity" codex`。让提供端的 Codex 继续使用原有登录和配置，避免网关循环调用自身。

~~~toml
model_provider = "singularity"
model = "gpt-6.2-sol"

[model_providers.singularity]
name = "Singularity"
base_url = "http://127.0.0.1:8787/openai/v1"
wire_api = "responses"
~~~

Windows 上可将相同配置保存到 `%USERPROFILE%\.codex-singularity\config.toml`。在单独的 PowerShell 窗口运行以下命令，结束后关闭该窗口。请从原来的环境启动提供端 Singularity，保留它的登录和模型缓存。

~~~powershell
$env:CODEX_HOME = Join-Path $env:USERPROFILE '.codex-singularity'
codex
~~~

### Claude Code 和 Claude Desktop

~~~sh
curl -fsS http://127.0.0.1:8787/claude/v1/models
ANTHROPIC_BASE_URL=http://127.0.0.1:8787/claude ANTHROPIC_AUTH_TOKEN=local claude --model claude-sonnet-5-6
~~~

第二条命令只对本次 Claude Code 进程设置网关。Claude Desktop 的 Gateway 同样填写 `http://127.0.0.1:8787/claude`。请从 `data[].id` 中选择要使用的模型。Claude 名称是兼容别名，实际推理由提供端的 Codex 完成。

### 模型发现

OpenAI 目录返回 `object` 和 `data`，只包含提供端缓存中的可见模型。Claude 目录返回 `data`、`has_more`、`first_id` 和 `last_id`，只列出可用的内置映射和自定义别名。Claude 支持按 `limit`（1–1000，默认 100）、`before_id` 和 `after_id` 分页。

查询单个模型时，请使用目录返回的 `data[].id`，不限于当前页。未列出的模型详情返回 404。没有可列出的模型时，列表接口返回 HTTP 200 和 `data: []`。推理或令牌计数请求缺少 `model`、传入空值、未知 ID 或占位名称 `codex`、`claude-codex`、`default` 时会返回 HTTP 400。

~~~sh
curl -fsS http://127.0.0.1:8787/openai/v1/models/gpt-6.2-sol
curl -fsS 'http://127.0.0.1:8787/claude/v1/models?limit=2'
curl -fsS http://127.0.0.1:8787/claude/v1/models/claude-sonnet-5-6
~~~

模型发现还兼容 `/claude/models`、`/models` 和重复的 `/v1/v1/models`。无协议前缀的 `/v1/models` 依据 `anthropic-version` 或 `x-api-key` 判断是否返回 Claude 格式。建议始终配置带协议前缀的地址。

## 模型映射

在提供端打开「模型映射」。OpenAI 请求使用可见的 Codex 模型 ID，Claude 请求使用对应的 Claude 名称。映射保存在提供端，修改后对新请求生效。切换目标后请重新查询目录。

### 内置映射

下表是[内置映射](../crates/bridge/src/models.rs)。OpenAI 目录随提供端的模型缓存变化。Claude 目录按 OpenAI 目录的顺序排列，只列出可用的映射，每个目标显示一个名称，最多 9 个。

| Claude 名称 | 请求中的 `model` | Codex 目标 |
| --- | --- | --- |
| Opus 5.6 | `claude-opus-5-6` | `gpt-6.3-astra` |
| Opus 5.5 | `claude-opus-5-5` | `gpt-6.2-astra` |
| Sonnet 5.6 | `claude-sonnet-5-6` | `gpt-6.2-sol` |
| Fable 5.2 | `claude-fable-5-2` | `gpt-6.1-terra` |
| Sonnet 5.5 | `claude-sonnet-5-5` | `gpt-6.1-sol` |
| Mythos 5.2 | `claude-mythos-5-2` | `gpt-6-astra` |
| Sonnet 5 | `claude-sonnet-5` | `gpt-6-sol` |
| Haiku 5.5 | `claude-haiku-5-5` | `gpt-6-luna` |
| Haiku 4.5 | `claude-haiku-4-5-20251001` | `gpt-5.6-luna` |

可以点击任一映射改选目标。显式传入 `opus`、`sonnet`、`haiku`、`fable` 或 `mythos` 时，使用表中该系列第一项。`best` 指向 Opus，`claude-haiku-4-5` 指向 Haiku 4.5。网关接受 Claude 模型名末尾的 `[1m]` 后缀，实际上下文长度由目标 Codex 模型决定。

### 自定义别名

1. 点击「新增映射」，输入客户端要使用的名称，例如 `claude-lab`。名称以英文字母或数字开头，允许点、短横线和下划线，最多 64 个字符。请避开已有模型名和快捷别名。
2. 选择具体的本机 Codex 模型并保存。在「自定义」中可以改名、修改目标或删除别名。点击「恢复内置映射」会重置 9 组映射并删除所有自定义别名。
3. 刷新客户端列表，或运行 `claude --model claude-lab`。多个名称指向同一个目标时，目录优先展示自定义别名，其次是手动调整的内置名称，最后是原有名称。其余有效映射标记为「未列出」，仍可在请求中显式填写。

[应用数据目录](design.md#设备状态与数据目录)中的 `model-mappings.json` 仅保存修改过的目标和自定义映射。独立节点可直接写入此文件。例如，将 Opus 5.6 改为使用 `gpt-6.2-astra`，添加别名 `claude-lab` 指向 `gpt-6.3-astra`。

~~~json
{
  "overrides": { "claude-opus-5-6": "gpt-6.2-astra" },
  "custom": { "claude-lab": "gpt-6.3-astra" }
}
~~~

没有配置文件时使用内置映射。升级时会忽略旧版默认模型字段、已移除的内置项以及跟随默认模型的映射。请为需要保留的别名选择具体目标。若格式错误或别名冲突导致网关返回 503，可修正文件或恢复内置映射。

## 流式请求示例

> [!NOTE]
> 每条命令都会发起一次真实推理，消耗当前提供端的额度。先确认「中转站」中的当前目标，任选一个示例即可。将 `"stream":true` 改为 `"stream":false` 可获取普通 JSON。

### OpenAI Responses

~~~sh
curl -N http://127.0.0.1:8787/openai/v1/responses \
  -H 'Content-Type: application/json' \
  -d '{"model":"gpt-6.2-sol","input":"只回复 OK","stream":true}'
~~~

### OpenAI Chat Completions

~~~sh
curl -N http://127.0.0.1:8787/openai/v1/chat/completions \
  -H 'Content-Type: application/json' \
  -d '{"model":"gpt-6.2-sol","messages":[{"role":"user","content":"只回复 OK"}],"stream":true}'
~~~

### Claude Messages

~~~sh
curl -N http://127.0.0.1:8787/claude/v1/messages \
  -H 'Content-Type: application/json' \
  -H 'anthropic-version: 2023-06-01' \
  -d '{"model":"claude-sonnet-5-6","messages":[{"role":"user","content":"只回复 OK"}],"max_tokens":64,"stream":true}'
~~~

## 会话、流式输出和工具

提供端通过标准输入输出管理常驻 Codex App Server，支持 JSON 和 SSE。网关兼容常用接口。`count_tokens` 按字节估算，`max_tokens` 通过提示约束，不能保证硬截断。请使用布尔型 `stream`，避免 `store: true` 或 `n` 大于 1 的多候选请求。

- 默认发送完整历史。调用方、模型、系统指令、工具定义和历史前缀等一致时可复用线程。本机响应头 `X-Singularity-Session` 显示 `new` 或 `reused`。
- 使用独立、随机的 `X-Session-Id` 可增量追加消息。该 ID 不提供鉴权。Responses 也可用最新的 `previous_response_id` 续接，续接成功后旧 ID 失效。最多缓存 64 个空闲线程，30 分钟后过期。
- 切换目标会影响后续请求。客户端重发的历史可能被新设备读取。重启或缓存过期后请重发历史，切换设备时建议新建会话。

### 工具调用与结果回传

客户端负责审批、执行和回传工具。每轮允许多项调用，结果可以乱序，须按 ID 一一对应。流式连接中断后请核对已执行的操作再重试。

| 协议 | 一轮中的调用 | 下一轮如何回传 | 限制为单项调用 |
| --- | --- | --- | --- |
| Claude Messages | 多个 `tool_use` 块 | `user` 消息中提交 `tool_result`，填写 `tool_use_id` | `tool_choice.disable_parallel_tool_use=true` |
| Chat Completions | `assistant.tool_calls` 数组 | 每项用一条 `role=tool` 消息，填写 `tool_call_id` | `parallel_tool_calls=false` |
| Responses | 多个 `function_call` 或 `custom_tool_call` | 用相应 `*_call_output` 提交 `call_id`，勿填输出项 `id` | `parallel_tool_calls=false` |

Codex Desktop 也会发送带 `name`、没有 `call_id` 的独立 `function_call_output`。提供端会把它作为用户提供的上下文保留。已发出的工具调用仍需按原 `call_id` 回传结果。下面是同一段 Responses 历史。第一项是独立上下文，后两项通过 `call_id` 配对。

~~~json
[
  {"type": "function_call_output", "name": "probe", "namespace": "sg", "output": "独立上下文"},
  {"type": "function_call", "call_id": "call_123", "name": "get_count", "arguments": "{}"},
  {"type": "function_call_output", "call_id": "call_123", "output": "42"}
]
~~~

回放 OpenAI 函数调用历史时，`arguments` 可为 JSON 对象或编码该对象的字符串。省略、`null` 和空白字符串按空对象处理。数组和无效 JSON 会返回 400。报错中的 `input[2]` 表示第 3 个输入项，`messages[0].tool_calls[1]` 表示第 1 条消息中的第 2 个工具调用。

设置 `SG_TOOL_DIAGNOSTICS=1` 可在标准错误流查看调用和匹配计数。客户端调度决定工具是否同时执行。

## 排错

先在**调用端**用[带响应正文的查询命令](sharing.md#验证远端调用)复现问题。健康检查只验证该机网关。模型查询会访问当前请求目标。若只有推理失败，请查看原请求的错误正文。

| 现象 | 检查项 |
| --- | --- |
| 目录可用但生成失败 | 目录来自缓存，请核对提供端的 CLI、登录状态、模型权限和额度 |
| 400 · 请求无效 | 对照模型目录检查 `model`，核对消息角色、工具 ID、参数类型和会话续接条件 |
| 400 · `Missing tool call field` | 若使用 Codex Desktop，请先更新**提供端**的 Singularity。仍报错时，按[工具消息格式](#工具调用与结果回传)核对报错位置、工具名和调用 ID |
| 401 · 缺少令牌 | 独立命令行节点需要节点的 `token`。桌面网关无需真实 API 密钥 |
| 403 · 来源被拒绝 | 使用应用显示的地址和端口，检查同网段开关与 Host。网页跨域请求会被拒绝，可用终端对照测试 |
| 403 · `Selected node has not granted access` | 在「中转站 → 同站设备」查看「本机访问对方」，请提供端[允许这台设备](sharing.md#从笔记本调用台式机) |
| 404 · 找不到接口或模型 | 核对协议前缀和版本号。检查模型 ID 是否在提供端可用，优先测试完整的模型列表路径 |
| 413 · 请求过大 | 请求体上限由目标决定，本机 16 MiB，远端 1 MiB。缩短历史或减小附件 |
| 503 · 服务不可用 | 根据 [`error.message` 判断在哪台设备处理](#排查-http-503) |
| 502 或 504 · 远端请求中断或超时 | 检查[连接路径](sharing.md#确认连接路径)和提供端 App Server。网关不会改投其他设备，重试前先核实工具执行情况 |

### 排查 HTTP 503

同样是 503，可能来自调用端的路由，也可能来自提供端的配置或 Codex。先看响应 JSON 里的 `error.message`。

| 错误正文 | 在哪里检查 | 处理步骤 |
| --- | --- | --- |
| `Selected node offline` | 调用端 | 在线目录里找不到已选 ID。等两端显示「中转站在线」，核对「当前请求目标」和提供端「本机」旁的 ID。若仍选中旧设备，请[改选新 ID](sharing.md#设备-id-变化后怎么办) |
| `Station unavailable` | 调用端 | 已选远端，但站点连接尚未初始化。打开「中转站」，按提示检查[设备身份](README.md#macos-无法加载设备身份怎么办)或站点配置，再点「重试连接」 |
| `Target state unavailable` | 调用端 | 无法读取[数据目录](design.md#设备状态与数据目录)中的 `target`。检查路径和读写权限，恢复后在界面重新选择目标 |
| `Invalid model-mappings.json on provider. Check model settings.` | 提供端 | 检查[映射文件](#自定义别名)的格式、别名和读取权限。恢复内置映射会删除自定义别名，请先备份 |
| `Codex unavailable. Check CLI and ChatGPT login.` | 提供端 | 打开「我的 Codex → 启动诊断」，检查[CLI 和登录状态](README.md#应用找不到-codex-cli-怎么办)，点「重新检测」。目录可用时推理仍可能失败 |

网关不会自动切换到另一台设备。需要先恢复本机推理时，在「中转站」点「切回本机」，确认本机已登录 Codex 并重新查询模型。

## 验证

`./scripts/check.sh` 在本机模拟 Codex，检查并发、续聊、流式事件和取消。下面的验收脚本需要已登录的 Codex，会使用真实额度。默认启动临时回环网关，也可在脚本名后追加已有端口号，此时请先确认所选目标。

~~~sh
cargo build --locked -p singularity-gateway --example native
python3 tests/live-tools.py       # Claude 同名工具及反序结果
python3 tests/openai-live.py      # 两个 OpenAI 入口的多工具回传
python3 tests/claude-live.py      # Claude Code 临时配置与恢复会话
python3 tests/codex-live.py       # Codex CLI 临时配置，执行两条算术命令
~~~

后两项需要相应客户端。若使用外部构建目录，可通过 `SG_NATIVE` 指定编译出的 `native` 可执行文件。
