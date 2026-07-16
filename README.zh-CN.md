<div align="center">
  <img src="assets/vespero-mark.svg" width="116" alt="Véspero Logo">
  <h1>Véspero</h1>
  <p><em>Una luz. Todos los rumbos.</em><br>一束光，所有方向。</p>
  <p><strong>一个固定代理入口之后的、可插拔多出口策略控制器。</strong></p>
  <p><a href="README.md">English</a></p>
</div>

> 连接留在原地，远方由你选择。

Véspero 为 sing-box、Mihomo、Hysteria2、mieru、浏览器和 Agent 提供一个固定的本地 HTTP/SOCKS5 地址。你只需在网页或 API 中选择，**新连接**便可以从本机网络、VPNGate 隧道或指定国家的 Tor 线路离开。

它是出口控制面，不把自己包装成匿名产品，不创造新的客户端协议，也不重新实现 Tor。

## 它如何工作

```text
无需修改的客户端
      │
      ▼
sing-box / Mihomo / Hysteria2 / 浏览器 / Agent
      │  HTTP 或 SOCKS5
      ▼
127.0.0.1:19080  ── Véspero relay ──┬── Direct
                                    ├── VPNGate · OpenVPN 隧道
                                    └── Tor · 本地 SOCKS 客户端
                                             ▲
                                  网页 / API 选择出口
```

relay 地址始终不变。切换出口只影响之后建立的 TCP 连接；已有连接继续沿原来的路径自然结束，不会被粗暴切断。

## 当前 Provider

| Provider | 网页类型标识 | 选择方式 | 实现 |
| --- | --- | --- | --- |
| Direct | `LOCAL` | 一键切换 | 直接使用宿主机网络 |
| VPNGate | `COMMUNITY` | 节点、国家、收藏、自动策略 | 管理 OpenVPN 进程，并把 relay socket 绑定到隧道接口 |
| Tor | `NETWORK · TCP` | 自动或 ISO 国家代码 | 管理一个本地 Tor 客户端，再通过 SOCKS5 链接 |

不同 Provider 最终都收敛到很小的内部路由模型：`Direct`、`Interface` 或 `SOCKS5 upstream`。未来增加新的出口，只需接入这一层，不需要用户修改代理入口。

## 已经实现

- 固定的 HTTP / SOCKS5 TCP relay，可选鉴权与连接数限制。
- Direct、VPNGate、Tor 运行时切换。
- 清楚区分出口类型的控制台，以及活跃出口、国家、健康检查和事件日志。
- 适合脚本与 Agent 的 Provider API。
- VPNGate 目录刷新、节点探测、收藏、国家/IP 类型策略、失败黑名单、watchdog 自动切换和隧道内 DNS。
- Linux 包、systemd、Windows 打包，以及旧 `VGL_*` 配置兼容。

## 从源码开始

Linux 是完整目标平台，因为 VPNGate 隔离依赖 `SO_BINDTODEVICE` 与策略路由。Direct 和 Tor 在 Windows 上也能使用。

准备 Rust、Node.js 22+、OpenVPN 与 Tor，然后：

```bash
git clone https://github.com/tianrking/Vespero.git
cd Vespero
sudo bash scripts/install.sh
```

控制面应保持本地监听，通过 SSH 打开：

```bash
ssh -L 18081:127.0.0.1:18081 root@你的VPS
```

- 控制台：`http://127.0.0.1:18081`
- 交互式 API 文档：`http://127.0.0.1:18081/docs`
- OpenAPI 文档：`http://127.0.0.1:18081/openapi.json`
- 固定 relay：`socks5://127.0.0.1:19080` 或 `http://127.0.0.1:19080`
- 配置：`/etc/default/vespero`
- 服务：`vespero.service`

安装脚本会把随机控制令牌保存在仅 root 可读的 `/etc/default/vespero`。需要时运行 `sudo grep '^VESPERO_TOKEN=' /etc/default/vespero` 读取。不要把无鉴权 relay 直接暴露到公网。

### 通过 HTTPS 端口公开控制面

如果 VPS 已有 Nginx 和 Let's Encrypt 证书，可以只公开带令牌鉴权的网页/API，而不公开 relay：

```bash
sudo VESPERO_PUBLIC_PORT=18443 bash scripts/install-nginx-control.sh control.example.com
```

访问 `https://control.example.com:18443`。Véspero 仍监听 `127.0.0.1:18081`，由 Nginx 在公网端口终止 TLS。relay 继续保持在 `127.0.0.1:19080`，避免服务器成为无鉴权的公开代理。

## 接到 sing-box 或 Mihomo 后面

sing-box outbound：

```json
{
  "type": "socks",
  "tag": "vespero",
  "server": "127.0.0.1",
  "server_port": 19080
}
```

Mihomo proxy：

```yaml
proxies:
  - name: vespero
    type: socks5
    server: 127.0.0.1
    port: 19080
```

用户客户端仍旧连接原来的 sing-box 或 Mihomo；变化只发生在服务器的上级出口。

## 用 API 选择出口

受保护接口使用 `Authorization: Bearer <token>`。内置 Swagger UI 位于 `/docs`，会列出全部控制接口，并可直接发送调试请求。点击 **Authorize**，只粘贴 token 本身（不要加 `Bearer ` 前缀），随后使用 **Try it out** 即可。供 Agent、SDK 生成器和外部自动化读取的 OpenAPI 3.1 文档位于 `/openapi.json`。

```bash
# 查看 Provider 与本机依赖是否可用
curl -H "Authorization: Bearer $TOKEN" http://127.0.0.1:18081/api/providers

# 直连
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"provider":"direct"}' \
  http://127.0.0.1:18081/api/egress/select

# 请求德国 Tor 出口
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"provider":"tor","country":"DE"}' \
  http://127.0.0.1:18081/api/egress/select

# 从 /api/nodes 选定一个 VPNGate 节点
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"provider":"vpngate","node_id":"NODE_ID"}' \
  http://127.0.0.1:18081/api/egress/select
```

旧的 `/api/connect`、`/api/autoconnect`、`/api/disconnect` 仍兼容；现在 disconnect 表示明确回落到 Direct，固定 relay 不会因此失效。Provider 切换过程本身采用 fail-closed：所选路线不可用时拒绝新连接，而不是悄悄从 Direct 泄出。

## 关键配置

| 变量 | 默认值 | 用途 |
| --- | --- | --- |
| `VESPERO_CONTROL` | `127.0.0.1:18081` | 网页/API 监听地址 |
| `VESPERO_RELAY` | `127.0.0.1:19080` | 固定 HTTP/SOCKS5 入口 |
| `VESPERO_TOKEN` | 安装时生成 | 控制面令牌 |
| `VESPERO_TUN` | `vespero0` | VPNGate OpenVPN 接口 |
| `VESPERO_TOR_CMD` | `tor` | Tor 可执行文件 |
| `VESPERO_TOR_SOCKS` | `127.0.0.1:19050` | Véspero 管理的 Tor SOCKS 端口 |
| `VESPERO_RELAY_USER` / `VESPERO_RELAY_PASS` | 空 | 可选 relay 鉴权 |

完整配置见 [`packaging/default.env`](packaging/default.env)。新的 `VESPERO_*` 优先；已有部署的 `VGL_*` 在迁移期仍然可以读取。

## Tor 的明确边界

Véspero 启动的是一个使用独立数据目录与本地 SOCKS 端口的 **client-only Tor 进程**。选择国家时，它写入 `ExitNodes {CC}` 与 `StrictNodes 1`，并等待 Tor 完成 100% bootstrap 后才激活路线。

- 当前 Tor relay 只支持 TCP。
- 国家是线路约束，不是永久或独享 IP。
- 某些国家可能没有可用出口，因此切换可能失败。
- Tor 不能替不安全的应用行为提供匿名保证。域名会以 SOCKS 域名请求交给 Tor，但端点安全仍然重要。

## 开发验证

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test

cd web
npm ci
npm run build
```

在 Linux 上，可以让 E2E 脚本启动真实服务，并在同一个代理端口上依次验证
Direct、Tor 自动出口、Tor 指定国家、VPNGate，以及最终回切 Direct。它会访问
公网 IP/地理服务，需要安装 `tor`、`openvpn`、`curl`、`jq`，并以 root 权限
创建 TUN；运行前需先构建后端与网页。

```bash
sudo VESPERO_E2E_FULL=1 ./scripts/e2e-linux.sh
```

全部通过时以 `E2E_RESULT=PASS` 结束。VPNGate 是实时变化的志愿者网络，因此
脚本会尝试多个当前 TCP 候选，而不是把单一节点当成永久可靠的基础设施。

Provider 扩展边界与并发语义见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)。

---

<div align="center"><em>Véspero 不要求客户端移动；它改变连接之外的天空。</em></div>
