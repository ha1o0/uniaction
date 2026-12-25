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

## 桌面开发与启动

macOS、Linux 和 Windows 使用相同的开发命令。先安装 Node.js 22.12 或更高版本、Rust stable 和下列系统依赖。

```sh
npm ci
npm run desktop:dev
```

Windows PowerShell 如限制执行 npm 脚本，可继续使用 `npm.cmd`。项目启动器会识别 `CARGO_HOME`，未设置时使用用户目录下的 `.cargo/bin`，无需修改全局 PATH。

### macOS

安装完整 Xcode，或使用 `xcode-select --install` 安装 Command Line Tools。Intel 与 Apple Silicon 均按本机架构编译。生成应用包和 DMG 可分别执行下面的命令。

```sh
npm run desktop:build -- --bundles app
npm run desktop:build -- --bundles dmg
```

应用包位于 `src-tauri/target/release/bundle/macos/Uniaction.app`，DMG 位于 `src-tauri/target/release/bundle/dmg/`。本机测试可直接打开应用包，对外分发时需配置 Apple 签名与公证。关闭到托盘后，可以通过托盘菜单或点击 Dock 图标重新显示主窗口。凭据保存在系统钥匙串。

### Linux

Ubuntu 24.04 / Debian 的桌面开发依赖可使用下面的命令安装。

```sh
sudo apt-get update
sudo apt-get install --yes build-essential pkg-config curl wget file \
  libwebkit2gtk-4.1-dev libxdo-dev libssl-dev \
  libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev
```

Fedora 使用对应的开发包。

```sh
sudo dnf install gcc gcc-c++ make pkgconf-pkg-config curl wget file \
  webkit2gtk4.1-devel openssl-devel libappindicator-gtk3-devel \
  librsvg2-devel libxdo-devel dbus-devel
```

Linux 桌面需有图形会话和会话 D-Bus，账号凭据使用 Secret Service。可使用已解锁的 GNOME Keyring，或桌面已有的兼容服务。无凭据服务时仍可管理本地构建，保存账号前需要先启用系统凭据服务。SSH 部署需要系统的 `ssh` 和 `sftp` 客户端。

```sh
npm run desktop:build -- --bundles deb
npm run desktop:build -- --bundles rpm
npm run desktop:build -- --bundles appimage
```

安装包分别位于 `src-tauri/target/release/bundle/deb/`、`rpm/` 和 `appimage/`。DEB / RPM 配置包含托盘和 D-Bus 运行库依赖，并推荐安装凭据服务及 SSH 客户端。托盘显示取决于桌面环境，GNOME 可能需要 AppIndicator 扩展。创建托盘失败时应用仍会打开，关闭窗口时正常退出。

### Windows

安装 Rust stable MSVC、Visual Studio C++ Build Tools、Windows SDK 和 WebView2。原有 Windows 启动方式继续适用。

```powershell
npm.cmd run desktop:dev
npm.cmd run desktop:build -- --bundles nsis
```

输出应用为 `src-tauri/target/release/uniaction.exe`，安装包位于 `src-tauri/target/release/bundle/nsis/`。首次打包需要下载 Tauri 官方安装器工具。

应用初次启动为空工作区。在“设置 → 账号与项目”连接账号并选择项目，或在“本地构建”添加工作目录、命令和产物 Glob。应用不注入演示账号或构建记录。

## Web 与 MCP

在桌面“设置 → AI 与 MCP”启用对应服务并复制连接信息。Web 页面输入会话密钥后连接；MCP 客户端使用复制的配置。MCP 写请求在“活动记录”中批准，调用方无法自行批准。

开发 Web 模式：

```sh
npm run dev:web
```

浏览器访问 `http://127.0.0.1:1420`；开发脚本启动隔离数据目录的 Rust 服务，随机会话密钥仅经子进程环境传递。

独立服务在 macOS / Linux 上运行 `uniaction-server`，Windows 上运行 `uniaction-server.exe`。使用相同程序加上 `--print-connection` 参数，可在另一个终端本地读取连接信息。该查询不初始化工作区、不修改任务状态。安装包附带 Web 前端资源，单独分发服务二进制时使用 `UNIACTION_DIST` 指向前端构建目录。

可用 `UNIACTION_DATA_DIR` 指定独立服务的数据目录，`UNIACTION_PORT` 指定监听端口；读取连接信息时使用同一端口设置。桌面和独立服务需使用不同端口。服务只监听本机，不提供公网多用户模式。

## 检查

```sh
npm run build
npm test
npx playwright install chromium
npm run test:e2e
npm run core:check
npm run core:test
npm run test:server
```

`test:server` 编译并复制独立服务到临时安装目录，验证随包资源、自定义端口、只读连接查询、运行状态保留与停止，再清理临时目录。

实际结果见 [验证记录](docs/VALIDATION.md)，结构与边界见 [架构文档](docs/ARCHITECTURE.md)。新增的 `.github/workflows/desktop.yml` 在 macOS、Ubuntu 和 Windows 上执行前端检查、核心测试、浏览器回归和桌面编译，实际运行结果以 CI 日志为准。真实远端账号、SSH 目标和系统通知展示仍需各自环境联调。SSH 使用系统 OpenSSH Agent，并要求预先建立主机信任。
