# Singularity Station

[项目首页](../../README.md) · [客户端加入指南](../../docs/sharing.md) · [架构](../../docs/design.md) · [安全说明](../../SECURITY.md)

中转站管理邀请码、成员、在线目录和 Relay 准入，每站最多 64 台设备。模型由提供端调用。只想连接现有站点时，请直接使用[桌面端加入指南](../../docs/sharing.md#加入同一个站点)。

已部署站点可直接查看[签发与审核邀请码](#邀请码与设备)、[清理旧设备](#清理旧设备)和[数据维护](#数据维护)。

## 部署顺序

1. [安装目录服务](#在-ubuntu-2604-安装)，保存好站点身份和成员库。
2. [配置站点发现](#连接自建站点)和[管理员账号、HTTPS](#账号与后台)。桌面用户只需一个 HTTPS 入口。
3. 需要跨网络回退时，先[配置 Iroh Relay](#配置-iroh-relay)，再让新设备加入，以便下发中继地址。
4. 先[验证站点发现](#上线检查)，再[签发邀请码](#邀请码与设备)供测试设备加入。默认要求邀请码，站内模型权限由每台提供端单独管理。

除特别说明外，以下命令从仓库的 `apps/station/` 目录执行。`192.0.2.10`、`station.example.org` 和 `relay.example.org` 是示例值，部署前请替换成自己的地址。

| 组件 | 监听 | 用途 |
| --- | --- | --- |
| Nginx | TCP 443 | 单一 HTTPS 入口，转发站点发现、后台和 Relay WebSocket |
| 证书验证，按需 | TCP 80 | 示例配置仅公开 ACME 验证路径 |
| 目录服务 | UDP 4242 | 设备登记、成员心跳和设备发现 |
| Iroh Relay，可选 | 本机 TCP 984、3340 和公网 UDP 7842 | HTTPS 中继和探测由 Nginx 转发，UDP 用于地址发现 |
| Relay 成员校验，可选 | 本机 TCP 9983 | Relay 新连接的成员检查 |
| 发现服务与管理后台 | 本机 TCP 9780 | 桌面端自动发现依赖此服务。通过 Nginx 提供 HTTPS 入口 |

## 在 Ubuntu 26.04 安装

以下步骤适用于新站点。先准备 Git、Rust stable、与入口主机名或 IP 匹配的受信任证书，以及能访问服务器的 SSH 会话。在服务器上构建。升级已有站点时保留身份、成员库和实际配置，不要重新初始化。

~~~sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config cmake ca-certificates nginx
cargo build --locked --release -p singularity-station
sudo install -m755 ../../target/release/singularity-station /usr/local/bin/
sudo install -m755 deploy/sg-station /usr/local/sbin/
sudo useradd --system --user-group --home-dir /var/lib/singularity --shell /usr/sbin/nologin singularity
sudo install -d -m700 -o singularity -g singularity /var/lib/singularity
sudo install -d -m755 /etc/singularity
sudo -u singularity env SG_DIR=/var/lib/singularity /usr/local/bin/singularity-station init | sudo tee /etc/singularity/station.id
sudo -u singularity touch /var/lib/singularity/members
sudo install -m600 deploy/station.env.example /etc/singularity/station.env
sudoedit /etc/singularity/station.env
~~~

编辑复制后的 [station.env](deploy/station.env.example)，按[下一节](#连接自建站点)设置三个变量。未设置 `SG_PUBLIC_STATION` 时不提供设备登记。默认需要允许 TCP 443 和 UDP 4242 入站。服务器无需开放桌面网关 8787。

~~~sh
sudo install -m644 deploy/singularity-station.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now singularity-station
sudo systemctl status singularity-station
sudo journalctl -u singularity-station -n 30 --no-pager
~~~

## 连接自建站点

在 `/etc/singularity/station.env` 启用以下三项。站点发现入口和 UDP 服务要用相同的 IP 或域名。`SG_CONSOLE_HTTPS_HOST` 只填主机，默认 HTTPS 端口 443 可省略。环境文件变动后执行 `sudo systemctl restart singularity-station`。

~~~sh
SG_PUBLIC_STATION=192.0.2.10:4242
SG_CONSOLE_PORT=9780
SG_CONSOLE_HTTPS_HOST=192.0.2.10
~~~

管理员完成 HTTPS 配置后，可在「数据概览」复制站点地址。用户按[使用自建站点](../../docs/sharing.md#使用自建站点)操作。客户端通过 HTTPS 自动获取公钥、UDP 端口和加入策略，通过 Iroh 确认设备登记。使用模型仍需提供端单独授权。

## 账号与后台

在服务器 Bash 中设置或重置管理员账号。用户名支持 3–48 个英文字母、数字、点、下划线或短横线，密码为 16–256 字节。后台使用 Argon2 校验密码，会话最长一小时。重置账号或密码后现有会话失效。

~~~bash
sudo -v
read -rsp 'New password: ' sg_password
printf '\n'
printf '%s\n' "$sg_password" | sudo sg-station passwd admin
unset sg_password
~~~

后台只绑定服务器回环地址。尚未设置 `SG_CONSOLE_HTTPS_HOST` 时，可在管理机通过 SSH 隧道访问回环服务。此时不会提供自动发现。已配置 HTTPS 的站点跳过此步。

~~~sh
ssh -N -L 127.0.0.1:9780:127.0.0.1:9780 user@192.0.2.10
~~~

对外提供站点发现时，请使用 [Nginx 示例](deploy/console.nginx.conf)，替换全部示例 IP，调整证书路径并加载到 Nginx 的 `http` 上下文。首次申请证书前只启用 80 端口的 ACME 验证路径，证书就绪后再安装完整配置并执行 `nginx -t`。确认配置有效后执行 `sudo systemctl reload nginx`。仅公开必要路径。限制管理页面来源时，保留 `/.well-known/singularity`、`/relay`、`/ping` 和 `/generate_204` 对客户端的访问。

启用 `SG_CONSOLE_HTTPS_HOST` 后，后台会检查 Host、HTTPS Origin 和 Secure Cookie，请通过配置的 HTTPS 入口登录。遇到 403 时检查浏览器地址、代理传递的 Host 和 Origin 是否一致。请勿直接公开 9780。

[续签任务](deploy/sg-console-renew.service) 和 [定时器](deploy/sg-console-renew.timer) 按 `/opt/sg-certbot/bin/certbot` 及证书名 `sg-console` 编写。按实际部署修改后安装到 `/etc/systemd/system/`，启用定时器并执行一次续签演练。

~~~sh
sudo systemctl daemon-reload
sudo systemctl enable --now sg-console-renew.timer
sudo /opt/sg-certbot/bin/certbot renew --cert-name sg-console --dry-run
~~~

## 上线检查

1. 在服务端运行 `sudo sg-station require-invite`。新站点应返回 `on`。查看 `sudo systemctl status singularity-station` 确认服务正在运行。
2. 在外部设备运行以下只读命令，用自己的站点入口代替示例。响应应包含 `station_id`、`udp_port` 和 `require_invite`。将返回的身份与服务端的 `/etc/singularity/station.id` 核对。

~~~sh
curl -fsS https://station.example.org/.well-known/singularity
~~~

3. 在桌面端打开「中转站 → 手动配置」，填站点地址并点「测试连接」。成功时会显示加入方式，测试不会登记设备。
4. 为两台测试设备[签发邀请码](#邀请码与设备)，完成[加入和单向授权](../../docs/sharing.md#从笔记本调用台式机)。从调用端查询模型列表，检查「当前请求目标」和连接路径。撤销访问后再次查询应失败。

| 现象 | 检查项 |
| --- | --- |
| 发现返回 404 | 检查三个站点环境变量和主机名是否一致，确认 Nginx 转发发现路径 |
| 发现成功但连接测试超时 | 核对 UDP 端口、站点 ID 和主机防火墙，确认域名指向目录服务 |
| HTTPS 入口返回 502 | 检查 Nginx 上游。站点 HTTP 服务和 Relay 使用不同的回环监听端口 |
| 已登记设备只能直连 | 检查启用 Relay 的时间、设备保存的配置、证书与成员校验。站点在加入时下发中继配置 |

## 邀请码与设备

在后台「数据概览」切换 **加入需要邀请码**，默认开启。开关持久化到 SQLite，无需重启。也可用 `sudo sg-station require-invite` 查询，追加 `on` 或 `off` 即可切换。

- 开启时，新设备必须持有效邀请码。需要人工审核的申请必须获批后再用原码加入。
- 关闭时，任何知道站点地址的人都可直接登记并查看在线设备和网络地址。移除的设备也能自行重新加入。建议仅在需要时短暂开放。重新开启不会移除已登记的设备。
- 两种方式都保留设备身份校验和模型访问授权。站点按登记时的策略决定是否接纳无邀请码请求，无效邀请码不会自动触发直接加入。

后台可以批量签发、复制、撤销邀请码，批准或拒绝申请，移除设备。也可以在服务器上执行以下命令。请将变量替换为列表输出中的完整 ID 或摘要。

~~~sh
sudo sg-station invite 60 1          # 60 分钟，一次，免审批
sudo sg-station invite 1440 5 review # 一天，五次，需要审批
sudo sg-station invites
sudo sg-station pending
sudo sg-station approve "$DEVICE_ID"
sudo sg-station reject "$DEVICE_ID"
sudo sg-station enrolled
sudo sg-station remove "$DEVICE_ID"
sudo sg-station revoke "$INVITE_DIGEST"
~~~

- 有效期 1–43200 分钟，每码 1–64 次。提交审核即占用一次，拒绝不返还。审批通过后需在过期前使用原码重试。
- **有效邀请码明文存储。** 仅通过私密渠道分发。撤销或到期会清理待审申请，已登记成员不受影响。次数耗尽且无待审申请后清除明文和备注，保留同设备重试所需的记录至过期。
- 静态成员由 `/var/lib/singularity/members` 管理，每行写完整设备公钥、空格和显示名称。静态成员无法从客户端主动退出。使用邀请码的站点也应保留该文件，可以为空。

### 清理旧设备

后台「设备管理」列出已登记成员，包括离线设备。桌面端的「同站设备」只列出当前在线的成员。普通断网、休眠或关闭应用都可能使设备暂时离线，请先确认旧身份已停用。

1. 请设备持有人在「中转站」核对当前的「本机」短 ID。在后台展开「设备公钥」，区分要保留的新记录和已停用的旧记录。若无法唯一确认旧记录，先保留。
2. 若因更换身份而清理，先让调用端[选中新设备并验证调用](../../docs/sharing.md#设备-id-变化后怎么办)。在旧设备所在行点「移除」并确认。使用命令行时，`sg-station remove` 需要完整设备 ID。
3. 刷新列表，确认旧记录消失，其他成员仍在。调用端保存的请求目标不会随之更新。

移除生效后，新 Relay 连接会被拒绝，已有连接可能仍在。目录在下次同步时通知设备，已派发的请求可能执行完。需要立即停止共享时，在提供端撤权。若站点允许直接加入，已移除的设备仍可自行登记。

## 配置 Iroh Relay

不配置 Relay 时只尝试直连。下例将 Relay 和目录服务部署在同一主机。使用上方相同的 IP 或域名与受信任的证书，放行 TCP 443 和 UDP 7842。

~~~sh
cargo install iroh-relay --version 1.7.0 --features server --locked
sudo install -m755 "$HOME/.cargo/bin/iroh-relay" /usr/local/bin/
sudo useradd --system --user-group --no-create-home --shell /usr/sbin/nologin singularity-relay
sudo install -m640 -o root -g singularity-relay deploy/relay.example.toml /etc/singularity/relay.toml
sudo install -m644 deploy/iroh-relay.service /etc/systemd/system/
sudoedit /etc/singularity/relay.toml /etc/singularity/station.env
~~~

1. 在 [Relay 配置](deploy/relay.example.toml) 中将 `hostname` 和 `relay_urls` 改为同一个 HTTPS 入口的主机及根 URL。Nginx 在 443 转发 `/relay`、`/ping` 和 `/generate_204`，Relay 的两个 TCP 监听只绑定回环。
2. 在 `station.env` 启用 `SG_RELAY=https://192.0.2.10/` 和 `SG_RELAY_AUTH_PORT=9983`，与模板中的 `access.http.url` 一致。升级时保留已有的准入端口和对应权限。
3. [Relay 服务](deploy/iroh-relay.service) 通过 systemd 的 `LoadCredential` 读取与 Nginx 相同的证书。证书名变化时同步修改两个服务及续签任务。[续签任务](deploy/sg-console-renew.service) 生效后会重载 Nginx 并重启已运行的 Relay。升级自私有 CA 时，取消 `SG_RELAY_CA_FILE` 和 `SG_RELAY_CA`，更新已登记设备的旧 CA 配置或重新加入。

~~~sh
sudo systemctl daemon-reload
sudo systemctl restart singularity-station
curl -fsS -X POST -H "X-Iroh-Endpoint-Id: $(cat /etc/singularity/station.id)" http://127.0.0.1:9983/relay-auth
# 返回 true 后启动中继
sudo systemctl enable --now iroh-relay
sudo systemctl status iroh-relay singularity-station
~~~

## 数据维护

升级前停止服务或使用一致性快照，备份 `/var/lib/singularity`、`/etc/singularity` 及证书，限制备份访问。`identity` 决定站点身份，`station.sqlite3` 包含设备、邀请码和管理员校验数据。旧版 `enrollment.json` 只在首次建库时导入已有设备及有效待审记录。之后以 SQLite 为准，不要删除数据库后重新导入旧文件。手动证书续期后需重启 Relay。

## 独立命令行节点

在客户端电脑的 `apps/station/` 目录执行。为节点分配独立的私有目录，默认连接内置站点。自建站可在 `probe` 前执行 `export SG_JOIN_HOST=https://station.example.org`，用自己的地址替换示例。

~~~sh
cargo build --release --locked -p singularity-station
export SG_DIR="$HOME/.singularity-node"
bin=../../target/release/singularity-station
"$bin" init
"$bin" probe
~~~

根据 `probe` 的输出选择一种加入方式。看到 `joined` 后启动节点。已有配置可直接执行最后一项。

| 情况 | 命令 |
| --- | --- |
| `require_invite=true` | `"$bin" join`，从标准输入粘贴邀请码。若返回 `pending`，获批后用原码重试 |
| `require_invite=false` | `"$bin" join --open` |
| 已完成登记 | `"$bin" node` |

如果桌面网关也在运行，可为命令行节点指定不同的端口。

~~~sh
PORT=18787 "$bin" node
~~~

- 默认监听 `127.0.0.1:8787`。在浏览器打开回环地址（使用实际端口），使用 `SG_DIR/admin` 选择目标。调用模型接口时使用 `SG_DIR/token`。请勿向其他设备发送这两个文件或 `identity`。
- 默认禁止他人调用。向 `SG_DIR/allow` 每行写一个获准的设备公钥，清空文件可暂停共享。提供真实推理需要已登录的 Codex CLI。使用 `SG_DEMO=1` 可返回模拟结果。
- 在另一个终端设置相同的 `SG_DIR` 和 `bin` 后，可用 `"$bin" list` 查看在线设备，`"$bin" select "$DEVICE_ID"` 选择目标，`"$bin" select local` 切回本机。

## 测试

在仓库根目录执行 `./scripts/check.sh`，覆盖模拟推理、三节点互访、授权、退出重加、邀请码和后台。以下可选联调在 `apps/station/` 目录执行，需要本机安装 `iroh-relay`。节点 C 禁用 IP 传输以模拟直连不可用，另两个节点保留直连能力。

~~~sh
cargo build --locked -p singularity-station
SG_BINARY=../../target/debug/singularity-station SG_TEST_RELAY="$(command -v iroh-relay)" python3 ../../tests/integration.py
~~~

设置 `SG_TEST_DESKTOP` 为已构建的桌面可执行文件路径可启用隔离的 GPUI 测试。单独设置 `SG_TEST_CODEX=1` 会调用真实 Codex 并消耗额度。macOS 还可以用 [build-station-macos.sh](../../scripts/build-station-macos.sh) 合并双架构命令行程序，测试 HTTP Relay 时需设置 `PROFILE=debug`，并设置 `SG_BINARY=../../target/universal/singularity-station` 运行测试。测试用 HTTP Relay 只在调试构建和本机回环下启用。
