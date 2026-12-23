# 验证记录

## 新版桌面构建与运行 — 2026-12-23

- 基于当前工作区的界面改动（包含 `src/workspace.css`）重新构建，未修改业务源码或覆盖已有改动。
- `npm.cmd run desktop:build -- --no-bundle`：TypeScript 检查、Vite 生产构建和 Rust release 编译通过；Rust 编译耗时 2 分 15 秒。
- 新 EXE：`src-tauri/target/release/uniaction.exe`，18,620,416 字节，修改时间为本机时间 2026-12-23 14:04:52；SHA-256 为 `897815e66e8053bcb282de3b48f531592e1d79bfd709aed1f2f141fc223422b3`。
- 关闭占用该路径的旧版桌面进程后，实际启动新 EXE（PID 52960）。恢复应用保存的最小化窗口状态后，确认主窗口标题为 `Uniaction`、窗口句柄为 `29823572`、可见且正常响应，保持应用运行。
- `npm.cmd test`：2 项通过。默认 `npm.cmd run test:e2e` 因缺少 Playwright Chromium 浏览器文件而未能启动测试；随后通过临时配置使用本机 Microsoft Edge，`npm.cmd run test:e2e -- --config .runtime/playwright-desktop-validation.config.ts`：3 项全部通过，临时配置已清理。覆盖账号筛选、虚拟日志、默认分支确认、六套主题和产物视图，已查看回归截图。界面回归使用 fixture，不代表真实 provider 联调。
- `npm.cmd run desktop:build -- --bundles nsis` 的前端及 release 编译完成，但 NSIS 3.13 官方工具下载超时，安装包未重新生成；现存 `Uniaction_0.1.0_x64-setup.exe` 仍为 2026-12-17 版本。
- 审查本轮操作未引入业务源码变更；`git diff --check` 通过。仅补充本验证记录，保留用户已有界面和文档改动；未执行真实远端发布或安装器安装。

## 最终交付确认 — 2026-12-23

- 核实 2026-12-17 的最终修复版 release EXE、独立服务与 NSIS 安装包均已生成，时间晚于对应源码修改；本次仅补齐进度和验证文档。
- 重新运行 `npm.cmd run core:test`：12 项通过；`npm.cmd test`：2 项通过；`npm.cmd run test:e2e`：3 项通过；`npm.cmd run test:server`：独立服务随包前端、端口、只读连接查询、运行状态保留与取消检查通过。
- 在 Kettu 终端启动 `npm.cmd run dev:web`，使用 `browser_navigate` 打开连接真实 Rust 服务的页面（HTTP 200），检查页面截图和控制台，无脚本错误。预览使用独立数据目录。
- 直接启动 `src-tauri/target/release/uniaction.exe`，窗口标题为 `Uniaction`，存在主窗口句柄且正常响应，保持窗口供用户查看。
- NSIS 安装包：`src-tauri/target/release/bundle/nsis/Uniaction_0.1.0_x64-setup.exe`，8,254,539 字节；SHA-256 为 `115ec729137a3fa9f39dc66698dbbf33f5af8cb2bf8b95c5bb4453dd1916c8be`。桌面 EXE 的 SHA-256 为 `762ae3c9a6291ace0ae9e9175b3ff0297f506fca35ef5bf26199c5b0e949f0fc`。
- 审查本次差异仅包含完成状态、实际校验结果与产物信息；未更改业务源码。真实远端账号、SSH、系统通知展示、安装器实际安装及 macOS/Linux 尚未联调。

## Phase 4 — 2026-12-17（续接原会话）

- `npm.cmd run build`：TypeScript 与 Vite 生产构建通过。`npm.cmd test`：2 项单元测试通过；修正 Vitest 误收集 Playwright 用例的执行范围。
- `npm.cmd run core:test`：12 项通过。复验多账号、日志、下载、Release、Webhook、生产部署确认、缓存边界与本地进程；新增 Windows 父进程退出后仍能通过 Job Object 结束后代的实际进程检查。
- 修正缓存测试的过期假设：归集后的路径已是管理目录副本；越界测试明确指向源文件，同时断言源文件和归集副本保留。生产缓存清理逻辑保持受控边界。
- MCP HTTP 验证覆盖无凭据、错误 Origin/Host、Web/MCP 密钥隔离、只读默认值、桌面专属审批、重复请求、16 个并发相同请求去重、配置变化后拒绝、过期请求不可执行但可拒绝清理、撤销写权限，以及参数类型校验。所有执行断言均检查实际本地文件副作用。
- `npm.cmd run core:check`：核心与全部目标检查通过。`npm.cmd run test:e2e`：3 项通过，复验双账号筛选、12,000 行虚拟日志、主分支确认、六套主题和产物视图。
- 真实 Rust 服务的 Web 页面检查通过，无页面脚本错误；正式桌面 EXE 实际启动并响应，查看了截图，验证桌面运行时标识、MCP/Web 启停和正式 Web 页面密钥登录，检查后还原用户偏好。
- `npm.cmd run test:server`：实际独立 EXE 从临时安装目录加载 `_up_/dist`；自定义端口返回正确；`--print-connection` 不创建数据目录，也不把正在运行的构建标为取消；随后停止测试进程并清理临时目录。
- 修复独立服务随包前端路径与连接查询副作用；Vite 忽略 Rust 编译、运行数据和测试输出目录，避免 Windows 编译文件锁触发 watcher 错误。
- Windows release 编译和最终修复版 NSIS 安装包已生成，续接时已确认产物与桌面启动。首次工具下载超时，改用已从官方地址下载的本机缓存，打包器哈希校验通过。
- 变更按本轮文件快照复核，受影响检查与既有回归均通过。外部 provider/Release/Webhook 使用 loopback HTTP fixture；真实账号、真实 SSH、系统通知展示、安装器实际安装和其他操作系统尚未验证。

## Phase 3 — 2026-12-17

- 前端生产构建 / 类型检查通过；Rust 核心 9 项测试通过。
- 新增实际自定义发布命令复制文件并校验内容，验证 prod 未确认时无文件副作用、强制确认标记与部署审计。
- 验证缓存清理拒绝源项目产物、拒绝管理目录之外文件、允许下载缓存文件且保留源文件。
- GitLab pipeline 与 Jenkins Folder → Multibranch → encoded branch Job 的受控 HTTP 接口验证通过。
- 修正 Windows cmd /C 对带引号命令的传参，以及扩展长度路径进入命令环境的兼容问题；复验自定义部署成功。
- SSH/SFTP 实现使用系统 OpenSSH Agent，严格检查主机密钥、非交互批处理、独立参数、上传后命令、10 分钟超时和部署记录。尚无真实 SSH 目标与密钥，未声称真机部署成功。

## Phase 2 — 2026-12-17

- MSVC Build Tools 17.14.47、VC 工具、Windows SDK 10.0.26100.0 安装完成；rustc 编译运行 MSVC smoke 程序通过。
- MSVC cargo build --bin uniaction --target x86_64-pc-windows-msvc 通过；桌面程序实际启动。
- npm.cmd run build、既有 3 项浏览器回归通过。
- 核心测试 7 项通过；新增实际本机进程 stdout/stderr、归集、进程树取消、重复启动拦截、越界 Glob 拦截；Release HTTP fixture 校验上传文件字节、正式发布确认和产物篡改拒绝；Webhook fixture 校验事件过滤和地址不落数据库。
- 真实远端 Release 和 Webhook 未推送。系统通知只完成 API 接入，需在本机授予通知权限后确认桌面展示。

实际检查完成后按阶段记录命令、结果、审查范围与未覆盖项。

## 环境

- Windows / x86_64；Node 26.13.1；npm 11.20.0（通过 npm.cmd 调用）。
- rustup 已安装 stable-x86_64-pc-windows-msvc；rustc 1.100.1 / cargo 1.100.1；rustfmt / clippy 已安装。
- WebView2、MSVC Build Tools 与 Windows SDK 均已安装，MSVC 编译和桌面启动已验证。

## 架构契约

目录契约、单向依赖、主分支确认、跨账号标识、凭据边界与数据库外键已审查。

## Phase 1 — 2026-12-17

- npm.cmd run build：类型检查与前端生产构建通过。
- npm.cmd test：2 项格式化 / 错误行检测检查通过。
- npm.cmd run test:e2e：3 项浏览器交互检查通过，覆盖双账号筛选、12,000 行虚拟日志及错误定位、默认分支二次确认、六套主题与产物页面，实际查看截图。
- GNU Rust 桌面 cargo check 通过；核心 cargo test 共 5 项通过，包含 loopback HTTP 双账号隔离、过期凭据隔离、日志 ZIP / 脱敏、产物下载 / SHA-256。检查针对本仓库当前未提交源码。
- 初轮检查发现表单标签和导航可访问名称不稳定，修正后复验通过；API fixture 补齐 Enterprise /api/v3 前缀后复验通过。
- 审查已修正大产物全量内存缓冲为分块写盘与哈希；外部存储重定向不携带 Authorization。
- GNU 桌面实际链接遇到 cdylib 导出数量限制，已移除桌面无用的 cdylib/staticlib，待复验。
- 真实账号和远端写操作尚未联调；测试数据只存在测试代码中，应用不注入演示数据。
