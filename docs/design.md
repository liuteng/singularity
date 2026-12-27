# Singularity · Rust 架构与运行机制

[使用指南](README.md) · [客户端接入](bridge.md) · [设备共享](sharing.md) · [Ubuntu 部署](../apps/station/README.md) · [贡献指南](../CONTRIBUTING.md)

客户端始终请求本机网关。提供端可以是本机，也可以是已授权的远端设备。中转站维护设备目录，Iroh Relay 在直连不可用时转发流量。

~~~mermaid
flowchart LR
    C["客户端"] -->|HTTP 8787| G["本机网关"]
    G -->|本机| L["本机 Codex App Server"]
    G -->|QUIC 直连| P["远端网关"]
    G -->|中继| R["Iroh Relay"]
    R --> P
    P --> D["远端 Codex App Server"]
    G -.-> S["中转站目录"]
    P -.-> S
~~~

实线表示请求去向，虚线表示设备和目录之间的通信。远端网关只处理发给自己的请求，避免两个节点互相转发。

## 组件边界

macOS 和 Windows 预览版共用 Rust 服务层，平台模块隔离身份存储、进程启动和数据目录。GPUI 负责显示状态和接收操作，Tokio 驱动网关、设备目录和推理任务。

| 组件 | 职责 |
|---|---|
| [桌面界面](../apps/desktop/src/main.rs) | 显示提供端状态、网关地址、在线设备和连接路径。确认目标切换和共享授权。 |
| [桌面服务](../apps/desktop/src/service.rs) | 读取配置、获取实例锁、绑定端口、管理设备身份和后台任务。 |
| [站点服务](../apps/station/src/lib.rs) | 管理邀请码、设备成员、在线目录、Relay 准入和后台。 |
| [平台适配](../crates/platform/src/lib.rs) | 查找 Codex、启动子进程和管理私有目录。 |
| [设备网络](../crates/p2p/src/lib.rs) | 管理 Iroh 端点、心跳、设备目录、目标和授权。 |
| [HTTP 与设备传输](../crates/gateway/src/transport.rs) | 验证来源和路径，按目标选择本机推理或独立 QUIC 流。 |
| [路径选择](../crates/p2p/src/routes.rs) | 按设备复用连接，读取 Iroh 当前路径，控制首次派发。 |
| [推理桥接](../crates/bridge/src/lib.rs) | 协议转换、线程复用、取消与增量响应。 |
| [进程通信](../crates/bridge/src/rpc.rs) | 启动常驻 Codex App Server，通过标准输入输出交换 RPC 请求和通知。 |

两个应用和四个共享 crate 使用同一个工作区与 `Cargo.lock`。桌面端不依赖站点的 SQLite、后台模板或密码校验代码。默认站点来自 [config/station.json](../config/station.json)，由 [注册模块](../crates/p2p/src/enrollment.rs) 在编译时嵌入。桌面端优先采用「手动配置」的选择，未选择时使用成对提供的 `SG_JOIN_HOST` 和 `SG_JOIN_ID`，最后使用内置站点。已加入的设备继续读取原成员配置。

## 启动与请求流向

1. 应用读取配置并获取目录锁，默认监听一个 HTTP 端口 8787。端口占用时可在窗口重试或尝试 18787。
2. 网关先启动 HTTP 服务，再由独立任务检测 Codex 和加载设备身份。仅在恢复或加入站点时建立 Iroh 端点。设备身份加载失败不会阻塞健康检查和本机推理。已选定远端时，站点未就绪会返回 503，可手动切回本机。
3. 客户端以 URL 前缀选择协议。网关检查连接来源、Host 和浏览器请求头，读取本次请求的目标。本机和启用的同网段入口共享该目标。
4. 本机请求直接交给 Rust 桥接。远端请求先查在线目录和对方授予的权限，再向目标设备发送请求。提供端复核调用方身份和本机授权，只调用自己的 Codex。
5. 提供端将结果以 JSON 或 SSE 返回。客户端负责审批和执行工具，按调用 ID 回传结果。切换设备只影响新请求，已发出的请求不会自动重放。

[平台层](../crates/platform/src/discovery.rs)在后台查找候选程序。设置 `LOCAL_CODEX_BIN` 时只检查指定路径。自动模式按 `PATH`、桌面版、常见安装目录的顺序尝试。[桥接层](../crates/bridge/src/rpc.rs)以 `app-server --stdio` 启动子进程，完成 `initialize` 和 `config/read` 后保留该进程，再用 `account/read` 检查登录。启动或初始化失败时自动尝试下一项，未登录时保留当前进程。启动诊断显示实际选中的路径。

## 设备发现与授权

| 阶段 | 实现 |
| --- | --- |
| [站点发现](../crates/p2p/src/discovery.rs) | `GET /.well-known/singularity` 仅返回站点身份、UDP 端口和邀请码策略。客户端保留原主机名，检查 HTTPS 证书，拒绝重定向。 |
| [设备登记](../apps/station/src/enrollment.rs) | 通过 `singularity/join/1` 提交邀请码或用户明确选择的直接加入请求。以 Iroh 连接身份为准。 |
| [登记策略](../apps/station/src/registry.rs) | 默认要求邀请码。开放登记时在 SQLite 写事务中复核开关与容量。每站最多 64 台设备，待审申请也占名额。 |
| [设备目录](../apps/station/src/lib.rs) | 使用 `singularity/station/1` 交换在线信息。设备每 2 秒更新一次，目录有效期为 9 秒。只向请求方返回它自身获授的权限。 |
| [模型调用](../crates/gateway/src/transport.rs) | 使用 `singularity/infer/1`。提供端按完整设备 ID 检查授权，调用方的 HTTP 客户端不能代替设备改变路由。 |

「中转站 → 同站设备」的「对方访问本机」来自本地授权名单，「本机访问对方」来自中转站为当前设备返回的授权状态。授权和切换请求目标分别确认。暂停站内共享会清空入站授权，局域网开关单独控制。详见[两列授权状态](sharing.md#看懂同站设备列表)。

## 直连与中继

登记成功后，客户端保存站点下发的中继配置。Iroh 可用中继协商连接。下面的等待窗口控制首次发送推理数据的时机，未配置中继时仅尝试直连。

| 阶段 | 当前行为 |
|---|---|
| 目录断线 | 新远端请求遇到空目录时最多等待 9 秒，随后重新检查目标与授权。 |
| 建立连接 | 同一目标共享拨号过程，建连超时 12 秒。每个请求独立开流。 |
| 首次派发 | 直连可用即发送。只有中继可用时给直连 3 秒优先窗口。建连后 6 秒仍无可用路径则失败。 |
| 连接复用 | 连接存活时不重复等待。Iroh 可在网络变化后迁移路径。路径显示反映当前选择，不能据此推算累计中继流量。 |
| 异常处理 | 目标离线返回 503，未授权返回 403。过期或失效连接可能返回 502 或 504。不会把请求转给其他设备。 |

### 部署端口

[Ubuntu 部署指南](../apps/station/README.md#部署顺序)列出了公网和回环端口。Nginx 通过同一个 HTTPS 入口提供站点发现、管理界面和 Relay 转发。桌面网关的 8787 端口只供本机和允许的局域网客户端使用，无需在服务器开放。

## 设备状态与数据目录

| 平台 | 默认数据目录 | 桌面设备私钥 |
| --- | --- | --- |
| macOS | `~/Library/Application Support/Singularity` | 目录下的 `identity` 文件 |
| Windows | `%LOCALAPPDATA%\Singularity` | 当前用户的 Windows 凭据管理器 |

自定义 `SG_DIR` 必须是仅当前用户可访问的绝对路径。同一目录只能运行一个桌面进程。macOS 在新目录中会生成独立身份，Windows 使用固定的凭据项，改变 `SG_DIR` 只切换配置目录。

### 设备身份

macOS 使用 32 字节的 Iroh 私钥，目录权限为 `0700`，文件权限为 `0600`。[首次创建](../apps/desktop/src/platform/macos.rs)时先写入同目录临时文件，再以不覆盖已有文件的方式保存。文件长度、属主、权限或链接数异常时会[提示重试](README.md#macos-无法加载设备身份怎么办)，保留原文件。

设备 ID 来自私钥对应的公钥。重启后应用加载同一身份，使用已保存的站点信息自动重连。首次从钥匙串版升级时不会导入旧私钥。若应用为已加入站点的 Mac 新建了私钥，会清除原站点的本地成员配置、入站授权和远端选择。原站点的成员记录及其他电脑的选择需要[分别处理](sharing.md#设备-id-变化后怎么办)。

### 配置与运行状态

| 文件 | 用途 |
| --- | --- |
| `settings.json` | 当前站点、Relay 配置及可选端口。已有端口设置优先于环境变量 `PORT` |
| `join-target.json` | 下次加入的站点。保存新地址不会改变当前连接。配置损坏时可在「手动配置」恢复默认 |
| `station-pins.json` | 按 HTTPS 入口保存已确认的站点公钥。站点公钥变化时需用户确认 |
| `allow` | 允许调用本机的设备 ID。暂停站内共享会清空此列表 |
| `target` | 当前请求目标，取值为 `local` 或完整远端 ID。目标离线时保留原选择 |
| `online.json` | 最近一次目录同步的设备与权限摘要，启动时清理，超过 9 秒不再使用 |
| `leave.pending` | 标记尚待站点确认的退出请求，重启后可继续处理 |
| `lan` | 局域网免密访问偏好，与站内授权独立 |
| `model-mappings.json` | 提供端的[内置映射修改与自定义别名](bridge.md#模型映射) |

[测试连接](sharing.md#使用自建站点)使用临时身份验证站点公钥，不兑换邀请码。实际加入时使用本机身份再次核验并接收中继配置。主动退出时先暂停共享、切回本机，收到退出或移除确认后才清理本站状态。普通断网只触发重连。

「请求记录」在内存中保留最近 30 条本机 HTTP 标准接口记录。会话复用由提供端进程管理，进程重启后请回传完整历史。

## 开发验证

[贡献指南](../CONTRIBUTING.md#运行检查)列出了通用测试。本节补充 macOS 窗口恢复、资源生成和打包验收。

窗口恢复时，AppKit 可能向已失焦的窗口补发焦点通知。桌面端会合并创建窗口期间来自 Dock 和菜单栏的重复打开请求。[窗口回归测试](../apps/desktop/examples/macos_activation.rs)检查 GPUI 能否正常处理同步触发的焦点回调。

在已登录的 macOS 图形会话中，运行 `cargo run --locked -p singularity-desktop --example macos_activation`。该测试对独立的隐藏窗口发送过期焦点通知，主线程阻塞超过 15 秒会以失败退出。测试不启动网关，也不读取设备身份。

修改 [orbit.svg](../apps/desktop/assets/orbit.svg) 或 [Tray.svg](../apps/desktop/assets/Tray.svg) 后运行以下命令，生成 macOS 应用、侧栏、菜单栏和后台使用的 PNG。Windows 使用单独的 [Singularity.ico](../apps/desktop/assets/Singularity.ico)，更换品牌图标时需同步更新该文件，保留 16 到 256 像素的多尺寸图标。按[打包说明](releasing.md) 安装两个目标后，可在已登录的 macOS 桌面环境中从免安装包启动隔离演示窗口。`tests/smoke.py` 会分别等待网关就绪和 GPUI 初次绘制后的帧回调，只有 HTTP 响应无法通过测试。Apple Silicon 运行 x86_64 需要 Rosetta。

~~~sh
cargo run --locked -p singularity-desktop --example icons
./scripts/package-macos.sh
dir="$(mktemp -d)"
ditto -x -k "target/dist/Singularity-v$(python3 scripts/release.py version)-macOS-Universal.zip" "$dir"
python3 tests/smoke.py "$dir/Singularity.app/Contents/MacOS/Singularity" -arm64
python3 tests/smoke.py "$dir/Singularity.app/Contents/MacOS/Singularity" -x86_64
~~~

公网联调应分别检查直连、受限网络下的中继以及网络恢复后的路径。两端均位于不同家庭 NAT 后的连接、Intel 真机和 Windows 真机仍需独立验收。详见[直连与中继测试](../apps/station/README.md#测试)。
