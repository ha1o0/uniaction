# Uniaction

多账号构建、产物与发布桌面工作台。Tauri v2 + React + TypeScript，业务能力由 Rust Core 提供；桌面端、Web 端和 MCP 复用同一套服务。

## 已实现

- GitHub 多账号与 Enterprise 实例、GitLab CI、Jenkins 嵌套目录和多分支 Job。
- 构建状态聚合、筛选、触发/重跑/取消、虚拟日志与错误定位。
- 本地命令构建、流式 stdout/stderr、进程树停止、产物副本归集与 SHA-256。
- 产物下载、历史体积对比、下载缓存清理、GitHub Release 上传。
- SSH/SFTP 与自定义命令部署、生产环境确认、部署和通知活动记录。
- 六套主题、系统托盘、窗口状态保存、系统通知和 Webhook 规则。
- 本机 MCP Server：默认只读，写请求需要开启权限并逐项在桌面批准，支持请求去重、配置绑定和过期检查。
- 本机 Web 服务与独立服务进程，使用独立会话密钥连接。

## Windows 开发与启动

本机已验证 Node、Rust stable MSVC、Visual Studio C++ Build Tools、Windows SDK 和 WebView2。

```powershell
npm.cmd install
npm.cmd run desktop:dev
```

构建正式应用及 Windows 安装包：

```powershell
npm.cmd run desktop:build -- --bundles nsis
```

输出应用为 `src-tauri/target/release/uniaction.exe`；安装包位于 `src-tauri/target/release/bundle/nsis/`。首次打包需要下载 Tauri 官方安装器工具。

应用初次启动为空工作区。在“设置 → 账号与项目”连接账号并选择项目，或在“本地构建”添加工作目录、命令和产物 Glob。应用不注入演示账号或构建记录。

## Web 与 MCP

在桌面“设置 → AI 与 MCP”启用对应服务并复制连接信息。Web 页面输入会话密钥后连接；MCP 客户端使用复制的配置。MCP 写请求在“活动记录”中批准，调用方无法自行批准。

开发 Web 模式：

```powershell
npm.cmd run dev:web
```

浏览器访问 `http://127.0.0.1:1420`；开发脚本启动隔离数据目录的 Rust 服务，随机会话密钥仅经子进程环境传递。

独立服务可运行 `uniaction-server.exe`，再在另一个终端执行 `uniaction-server.exe --print-connection` 本地读取连接信息。该查询不初始化工作区、不修改任务状态。安装包附带 Web 前端资源；单独分发服务二进制时，使用 `UNIACTION_DIST` 指向前端构建目录。

可用 `UNIACTION_DATA_DIR` 指定独立服务的数据目录，`UNIACTION_PORT` 指定监听端口；读取连接信息时使用同一端口设置。桌面和独立服务需使用不同端口。服务只监听本机，不提供公网多用户模式。

## 检查

```powershell
npm.cmd run build
npm.cmd test
npm.cmd run test:e2e
npm.cmd run core:check
npm.cmd run core:test
npm.cmd run test:server
```

`test:server` 编译并复制独立服务到临时安装目录，验证随包资源、自定义端口、只读连接查询、运行状态保留与停止，再清理临时目录。

实际结果见 [验证记录](docs/VALIDATION.md)，结构与边界见 [架构文档](docs/ARCHITECTURE.md)。本轮已在 Windows 验证；macOS/Linux、真实远端账号、SSH 目标和系统通知展示仍需各自环境联调。SSH 使用系统 OpenSSH Agent，并要求预先建立主机信任。
