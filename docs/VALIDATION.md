# 验证记录

## 输入框闪烁光标圆角裁剪修复 — 2026-12-25

- 复查此前原生窗口截图 `caret-before-active.png` 后确认，问题出在输入框聚焦时闪烁的插入光标（caret）左侧被裁成弧形，而非鼠标指针。根因是 `src/styles.css` 与 `src/workspace.css` 对 `input` 统一设置了 `border-radius: 7px`，而 `.global-search input` 与 `.filter-search input` 重置了 `border: 0; padding: 0` 却未重置 `border-radius`，导致 macOS WKWebView 中光标位于起始位置时左侧被 `7px` 圆角裁剪。
- 还原了 `src/workspace.css` 中此前误加的鼠标指针变量和 `cursor: var(--text-cursor)` 规则，改为在 `.global-search input` 与 `.filter-search input` 上添加 `border-radius: 0;`，外层搜索框圆角视觉保持不变。`.log-toolbar input` 保留了 `padding: 4px 7px`（水平内边距等于圆角），在 WKWebView 实测中光标笔直未被裁剪。
- 使用本机 macOS 27.3.1 / WKWebView 复现并对比：`border-radius: 7px` + `padding: 0` 稳定复现弧形半月状光标，`border-radius: 0` + `padding: 0` 在浅色与深色背景下均为笔直正常光标；检查生产构建产物 `dist/assets/index-Cbujmyqk.css` 计算样式，`.global-search input` 与 `.filter-search input` 的 `border-radius` 均为 `0px`，`cursor` 为 `auto`，深浅主题 `caret-color` 正常。
- `npm run build`（含 `tsc --noEmit` 与 Vite 构建）、`npm test`（2 项单元测试）、`npm run test:e2e`（4 项浏览器回归）全部通过。`npm run desktop:build -- --bundles app -- --locked` 通过，Rust release 编译耗时 43.75 秒，重新生成 22.20 MiB 的 `Uniaction.app`；9 个前端资源文件与 `dist` 逐文件一致，不含残留 `--text-cursor`；ad hoc 签名并通过 `codesign --verify --deep --strict --verbose=2`。
- 用户完成钥匙串授权后重启 `Uniaction.app`（PID 42036），原生 WKWebView 正常加载 `tauri://localhost/` 与 `/assets/index-Cbujmyqk.css`，无后端连接错误；聚焦全局搜索后 `globalSearch` 与 `filterSearch` 的 `borderRadius` 均为 `0px`、`cursor` 为 `auto`、`hasFocus` 为 `true`。截取实时原生窗口快照 `restarted-snap-20261225.png` 并目视确认，全局搜索框内闪烁的插入光标已恢复为笔直竖线，用户实机确认通过。
- 已审查 `src/workspace.css` 差异并确认仅保留原有聚焦轮廓覆盖与新增的两处 `border-radius: 0;`，未改动任何业务逻辑、数据或凭据处理。

## 输入框聚焦样式更新 — 2026-12-23

- 复现全局搜索聚焦后同时出现 2px 的 `:focus-visible` 外轮廓和 2px 阴影。为文本输入框、下拉框和文本域增加聚焦样式覆盖，移除外轮廓与阴影，保留边框颜色变化。选择器排除复选框和单选框，按钮的键盘焦点样式保持原样。
- `npm test` 的 2 项单元测试和 `npm run test:e2e` 的 4 项浏览器回归通过。最终选择器调整后重新运行浏览器回归，4 项再次通过。
- 通过临时 Playwright 检查验证六套主题的全局搜索、普通表单输入框及多行文本域，聚焦后的 `outline-style` 与 `box-shadow` 均为 `none`。按钮仍能通过键盘获得可见焦点轮廓。临时检查首次因“工作目录”同时匹配容器和输入框而中止，改用 textbox 角色准确定位后全部通过，未更改业务组件。
- 在 Kettu 浏览器打开最终生产资源，实际聚焦全局搜索，确认外轮廓及阴影均为 `none`，当前样式文件为 `index-D7w307W7.css`。生产预览未连接后端，仅用于验证页面样式。
- 桌面应用正在重新打包，完成后补充原生页面和聚焦效果检查结果。

## 桌面白屏修复 — 2026-12-23

- 用户反馈窗口空白后，直接检查运行中的正式桌面进程。WKWebView 的 URL 为空，JavaScript 上下文为 `about:blank`，没有根节点、页面脚本或 Tauri 运行时。此前以窗口可见判断启动成功的检查不充分。
- 相同生产资源通过本机预览可正常渲染。对实际桌面 WebView 重新加载 `tauri://localhost/` 后，页面完成加载，根节点有子元素，显示“构建总览”和“桌面工作台”，临时采集的启动错误列表为空。通过 WKWebView 原生快照取得并查看了实际桌面页面截图。生产预览未连接后端，显示连接错误，其结果只用于排除静态资源无法渲染。
- 将主窗口改为核心、凭据初始化和托盘状态准备完成后，使用原有窗口配置显式创建，避免首次 WebView 导航与同步钥匙串授权等待重叠。窗口标签、大小、权限、窗口状态插件和前端服务契约保持原样。已审查相对此次修复前快照的差异，业务数据、provider 请求和凭据保存逻辑均未修改。
- `npm run desktop:build -- --bundles app -- --locked` 通过，包含 TypeScript、Vite 和原生 release 编译，Rust 编译耗时 1 分 03 秒。应用包重新执行本机 ad hoc 签名，严格签名校验通过。
- `npm test` 的 2 项单元测试、`npm run core:test -- --locked` 的 17 项 Rust 测试、`npm run test:e2e` 的 4 项浏览器回归全部通过。浏览器和远端服务测试使用受控 fixture，不代表真实 provider 或 SSH 部署。
- 白屏修复版进程 PID 79173 在用户完成系统授权后正常加载 `tauri://localhost/`，文档状态为 `complete`，根节点有内容，主窗口为 1440×940，显示“桌面工作台”和页面标题，5 个主导航按钮存在，没有后端连接错误。该次检查未通过调试器重新导航。后续输入框样式更新继续保留此修复。

## 桌面应用更新 — 2026-12-23

- 基于当前工作区重新构建 macOS arm64 应用，包含仓库分页、显式搜索和缓存相关改动。本轮没有修改业务源码，构建前后逐文件哈希一致，保留全部已有未提交改动。
- 更新前备份原有应用包和 SQLite 数据库至 `.runtime/desktop-update-20261223-171916/`，重启前再次通过 SQLite backup 保存一致性快照。重启时没有正在运行的本地构建或部署。
- `npm run desktop:build -- --bundles app -- --locked` 通过，包含 TypeScript 检查、Vite 生产构建和 Rust release 编译。Rust 编译耗时 59.80 秒，生成 `src-tauri/target/release/bundle/macos/Uniaction.app`。包内 9 个 Web 资源文件与本轮 `dist` 逐文件一致。
- 打包后首次签名校验发现只有链接器生成的临时签名，缺少应用资源签名。执行 `codesign --force --sign - src-tauri/target/release/bundle/macos/Uniaction.app` 后，`codesign --verify --deep --strict --verbose=2` 通过。本机应用使用 ad hoc 签名，未执行 Apple Developer ID 签名或公证。签名后主程序为 14,583,424 字节，SHA-256 为 `a26e1c86df8ac29329c0698e3de9b2cf20f5934e23ffd3df2628c0df7e2827c8`。
- `npm test` 的 2 项单元测试通过。`npm run core:test -- --locked` 的 17 项 Rust 测试通过，包含数据库迁移、仓库分页持久化、缓存刷新后保留监控设置、搜索参数与分页链接检查、限流等待，以及既有日志、产物、Release、部署、MCP 和本地进程回归。
- `npm run test:e2e` 的 4 项浏览器回归全部通过，覆盖账号筛选、虚拟日志、默认分支确认、主题、产物，以及仓库分页、显式搜索和缓存。已查看仓库选择器回归截图。远端接口使用受控 fixture，本轮没有执行真实远端发布或 SSH 部署。
- `npm run test:server` 两次均在 15 秒后报 `Server startup timed out`，独立服务检查未通过。同时检测到 macOS SecurityAgent 授权窗口，桌面进程采样确认启动正等待 `SecKeychainFindGenericPassword` 返回。没有改动凭据库或授权设置来跳过系统确认。
- 原桌面进程 PID 25582 已通过系统退出请求正常结束。已启动新版应用进程 PID 22903，正式数据库成功由版本 1 升级为版本 2，新增仓库分页缓存表，`PRAGMA quick_check` 返回 `ok`。账号、项目、本地任务、发布目标、通知规则和偏好记录的内容哈希均与重启前一致。
- 用户完成 macOS 钥匙串授权后，复验确认新版进程 PID 22903 保持运行，1440×940 主窗口已显示在屏幕上。进程采样显示 AppKit 事件循环运行，已不再等待钥匙串读取。当前系统未授予屏幕录制及辅助功能权限，本轮未执行原生控件自动化。
- 授权后再次执行 `npm run test:server`，仍在 15 秒后报 `Server startup timed out`，并再次观察到系统授权窗口。独立服务检查仍未通过，测试进程已清理。
- 授权后数据库版本为 2，`PRAGMA quick_check` 返回 `ok`。记录数量保持一致，项目、本地任务、发布目标、通知规则和偏好记录内容哈希与重启前一致。账号仅 `lastCheckedAt` 和 `status` 随后台检查变化，账号身份、实例地址、认证类型及凭据引用保持一致。账号当前状态为 `unreachable`，尚未验证真实账号连接成功。对实例基础地址的无凭据连接检查返回 HTTP 200，该结果仅说明基础地址可访问。
- 已审查本轮差异并执行 `git diff --check`，检查通过。与更新前逐文件哈希对比确认，本轮仅新增本节验证记录，已有验证文档内容保持完整，业务源码及用户原有改动均未被修改。

## macOS 与 Linux 桌面适配 — 2026-12-23

- 本机环境为 macOS 27.0 / arm64、Xcode 27.2、Node 26.13.0、npm 11.20.0。通过 `npm ci --no-audit --no-fund` 安装项目依赖，通过官方 rustup 安装 Rust stable 1.100.1，使用 `--no-modify-path` 保留现有 shell 配置。
- 将 Tauri 和 Playwright 的前置命令改为通用 `npm`，Rust 启动脚本支持 `CARGO_HOME` 与系统 PATH 分隔符。补充 macOS Dock 恢复窗口、托盘创建失败时的窗口退出行为、Linux DEB / RPM 依赖、平台安装说明和三系统 CI 配置。前端仅替换本地路径及命令示例。
- `npm run build` 和 `node scripts/with-rust.mjs cargo check --manifest-path src-tauri/Cargo.toml --all-targets --locked` 通过，后者检查包含桌面特性。
- `npm test` 的 2 项单元测试通过。`npm run core:test -- --locked` 的 12 项 Rust 测试通过，包含新增的 Unix 父进程退出后停止后代进程测试，以及现有平台聚合、日志、产物、Release、部署确认、MCP 授权与缓存边界回归。
- 首次运行 `npm run test:e2e` 因本机缺少 Playwright Chromium 文件未能启动浏览器。通过 `npx playwright install chromium` 安装后复验，3 项浏览器回归全部通过，覆盖账号筛选、虚拟日志、默认分支确认、六套主题和产物视图。
- `npm run test:server` 通过，实际验证 macOS 独立服务从临时目录读取随包前端、自定义端口、只读连接查询、运行状态保留与取消，并清理测试数据。
- `npm run desktop:build -- --bundles app -- --locked` 通过，Rust release 编译耗时 1 分 51 秒，生成约 21.99 MiB 的 `src-tauri/target/release/bundle/macos/Uniaction.app`。包内可执行文件为 arm64，`Contents/Resources/_up_/dist/index.html` 存在。
- 通过 `open` 实际启动该应用包，检测到 Uniaction 原生进程（首次启动 PID 25582）和位于屏幕上的 1440×940 主窗口，本机正式工作区数据库正常初始化。检查结束后保持原生应用运行。系统未授予屏幕录制及辅助功能权限，本轮未取得原生窗口截图或自动化操作原生控件。
- 使用 `npm run dev:web` 启动隔离数据目录中的真实 Rust 服务，并通过 Kettu 的 `browser_navigate` 打开页面，HTTP 200。检查本地构建和自定义发布表单的通用路径与命令示例，查看了浏览器截图，控制台没有脚本错误。浏览器回归中的远端数据使用 fixture，该次页面检查连接本机 Rust 服务。
- 已审查当前差异并执行 `git diff --check`，没有修改平台 API、数据库模型、凭据存储方式和发布业务逻辑。使用临时自定义 `CARGO_HOME/bin` 中的可执行程序验证启动器正确读取自定义目录，检查通过后删除临时目录。CI YAML 可解析。当前没有 Linux 桌面环境，Linux 原生编译、安装和托盘展示需由对应环境或新增 CI 进一步验证，CI 尚未提交运行。Windows 本轮未实机复验。
- 检查结束后关闭临时浏览器标签、Web 开发服务和构建终端，保留独立打开的 macOS 原生应用。
- 远程平台、Release 和 Webhook 的自动化检查使用受控接口，本轮未使用真实远端账号或执行真实 SSH 部署。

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
