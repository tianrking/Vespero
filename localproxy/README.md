# Windows、macOS 和 Linux 本机 HTTP 代理

需要 Go 1.26.3 或更新版本。Windows 在仓库根目录运行 `vespero-local.cmd`，首次自动构建，更新源码后用 `./localproxy/build.ps1` 重建。macOS 和 Linux 在仓库根目录执行以下命令。

```sh
cd localproxy
go run ./build
../target/vespero-local
```

三个平台使用同一个 Go 构建工具。它在 target 临时目录复制锁定的 minivpn，补齐中间证书链、适配 SoftEther CBC 的 DATA_V1 帧并关闭保活包输出。直接 go build 会缺少这些修复。重建前先退出正在运行的程序。
```cmd
vespero-local.cmd
rem 若需明确指定 Mihomo HTTP 或 mixed 端口，改用下面这条
vespero-local.cmd -upstream http://127.0.0.1:7897
```

两种启动方式选一种。默认使用普通套接字，保留现有 TUN 路由，不自动读取系统或环境变量 HTTP 代理。显式上游同时用于 HTTPS 目录和 OpenVPN TCP 连接。上游不可用时不会回退直连。

打开 http://127.0.0.1:8888/ 搜索并选择节点。浏览器或其他应用只需设置一次 HTTP 代理 127.0.0.1:8888。页面和代理共用同一个监听端口。切换时旧连接关闭，新隧道验证前代理返回 503。手动选择只重试该节点，点击自动选择可恢复轮换。选择仅保留到进程退出。管理页面请使用完整的 http://127.0.0.1:8888/ 地址，勿改为 HTTPS。即使浏览器把回环地址交给本代理，服务也会在本机处理页面、状态和选节点请求。控制与转发只绑定回环地址，本机其他用户也可使用。按 Ctrl+C 停止。

```cmd
curl.exe -x http://127.0.0.1:8888 https://www.cloudflare.com/cdn-cgi/trace
curl.exe https://www.cloudflare.com/cdn-cgi/trace
route print -4
```

每五分钟更新兼容节点。两个页面均按入口国家和地区展示国旗及数量，支持按中文、英文、两位代码或 IP 搜索。点击国家仅筛选，点击连接后才切换。国旗来自本地 country-flag-icons 1.5.13（见 flags.LICENSE），不代表出口 IP 的独立定位结果。自动模式默认按 VPN Gate 目录顺序尝试 JP 节点，手动模式可跨国家选择。可选 -country KR、-node 指定入口 IPv4、-port 另设端口。入口与出口可能不同，国家取自目录。仅支持内嵌证书的 TCP AES-128-CBC/SHA1 配置。使用 gVisor 内存网络栈和隧道内 DNS，忽略推送的系统路由。通过隧道访问 api.ipify.org 做启动和每两分钟的连通检查，检查失败时，自动模式尝试下一节点，手动模式重试当前节点。

原 Rust 控制台绑定回环地址时，可在首页的「独立 HTTP 代理」面板切换默认 8888 服务的节点。自定义端口请直接访问对应端口的管理页面。minivpn v0.0.7 按配置 CA 验证证书链，未绑定服务器域名。志愿者出口可能记录流量，请使用 HTTPS，遵守节点用途限制。分发前请审查 minivpn 的 GPLv3 许可。

在 localproxy 目录运行 `go run ./build` 会先执行单元测试。

节点列表显示 VPN Gate 目录公布的 Ping（毫秒），每五分钟刷新目录。点击按延迟排序可将低延迟节点排在前面，缺失值排在末尾。当前隧道的 HTTPS 耗时来自本机经隧道请求 api.ipify.org 的完整时间，包含 DNS、建连、TLS 和响应读取，连接时及每两分钟更新一次。
