# 验证记录

## 上游 API 限流、ETag 与配额保护加固 — 2026-12-26

- **全局请求节流与退避（`src-tauri/src/core/mod.rs`、`src-tauri/src/core/providers.rs`）**：
  - 同账号请求串行锁基础上新增最小请求间隔：`GET`/`HEAD` 至少 **250ms**，写操作（`POST`/`PUT`/`PATCH`/`DELETE`）至少 **1000ms**（符合 GitHub 防二次限流建议）。
  - 扩展响应头解析：除 `Retry-After`、`X-RateLimit-Remaining`/`Reset` 外，补充解析 GitLab `RateLimit-ResetTime`（RFC 2822 / RFC 3339）和 `X-RateLimit-Limit`。
  - 新增配额余量软保护：当 `remaining < max(50, limit / 10)` 时记录 `low:{bucket}`，暂停自动后台轮询并保留余量给用户手动操作；`remaining == 0` 仍硬停所有请求直至 reset。
  - 无 `Retry-After` 的 `429` / `403` 二次限流改为指数退避（`60s → 120s → 240s → 480s → 900s`），成功 `2xx`/`3xx` 响应清零退避计数。
  - 冷却状态持久化至 `<app_data_dir>/rate_limits.json`，重启后继续生效；更新凭据或删除账号时清理对应冷却、退避与 ETag 缓存。
- **减少无效请求与封禁风险（`src-tauri/src/core/providers.rs`、`src-tauri/src/core/pipelines.rs`）**：
  - 新增 `api_get_json_cached`（`If-None-Match` / `ETag` → `304 Not Modified`，上限 2000 条），接入 `list_runs`、`find_github_workflow_run`、`sync_github_job_progress`，避免未变更轮询消耗 GitHub 主配额。
  - `refresh()` 区分后台与手动调用：后台跳过冷却及低配额账号；仅在账号无启用项目、状态异常或距上次检查 ≥ 10 分钟时才单独请求 `GET /user`；遇限流错误立即跳出该账号项目循环；遇 `401`/`403` 鉴权错误立即更新账号状态并停止后续项目请求。
  - `jenkins_post` 与 `publish_release` 附件上传补齐写操作 1s 间隔与限流响应头记录。
  - `reconcile_pipelines` 跳过冷却/低配额账号；派发 GitHub Actions 遇到限流错误保持 `queued` 等待冷却后重试，不再误判为永久 `failed`。
- **验证**：
  - 新增 `core::tests::rate_limit_protections_etag_backoff_low_quota_and_persistence` 测试，覆盖免冗余 `GET /user`、`If-None-Match` / `304`、低配额暂停后台而放行手动、二次限流指数退避（`60s → 120s`）、GitLab `RateLimit-ResetTime` 持久化重启生效及限流即刻中断循环。
  - `npm run core:check` 与 `npm run core:test -- --locked`（**28/28**）全部通过。
  - 关联 CI：`51916586458` 中 `desktop (ubuntu-24.04)` 与 `desktop (windows-latest)` 均已通过（`macos-latest` 运行中）。
- **轮询默认频率调整**：将 `pollIntervalSeconds` 默认值由 `30s` 调整为 `60s`、最小值由 `15s` 调整为 `30s`（`src-tauri/src/core/models.rs`、`src-tauri/src/core/mod.rs`、`src/App.tsx`、`src/features/Settings.tsx`、`tests/workspace.spec.ts`）；历史已保存 `15s` 的配置在后台轮询与设置下拉中自动兼容显示/钳制为 `30s`。

## Windows CI 修复：跨平台产物 Glob 绝对路径校验 — 2026-12-26

- GitHub Actions run `51915416808`：`desktop (ubuntu-24.04)` 与 `desktop (macos-latest)` 通过，`desktop (windows-latest)` 在 `core::runner_tests::runner_url_and_config_validation` 失败（`validate_artifact_pattern("/tmp/abs.zip")`）。
- 根因：Windows 上 `Path::new("/tmp/abs.zip").is_absolute()` 返回 `false`（仅带盘符的路径被视为 absolute，前导 `/` 或 `\` 属于 rooted），反之 Unix 上 `C:\abs.zip` 也不被视为 absolute。
- 修复（`src-tauri/src/core/runner.rs`、`src-tauri/src/core/runner_tests.rs`）：`validate_artifact_pattern` 补充前导 `/`、`\` 与 ASCII 盘符前缀（如 `C:`）拦截，并在单元测试中覆盖 `/tmp/abs.zip`、`\tmp\abs.zip`、`C:\abs.zip`、`C:/abs.zip`。
- 本地验证：`npm run core:check` 与 `npm run core:test -- --locked`（**27/27**）通过；提交推送后待 GitHub Actions `windows-latest` 复验。

## 产物中心与活动记录同步紧凑固定布局 — 2026-12-26

- **布局同步（`src/App.tsx`、`src/features/Artifacts.tsx`、`src/features/Activity.tsx`、`src/workspace.css`）**：
  - `App.tsx` 将 `page-body-fixed` 扩展至 `builds`、`artifacts`、`activity` 三页。
  - **产物中心**：复用 `.builds-layout` / `.builds-header` / `.builds-toolbar` / `.build-panel`，第 1 行合并标题 + 内联统计（`全部 / 本地 / 体积`）+ `SHA-256 校验` + `导入本地产物`，第 2 行保留来源标签页与搜索框（移除重复的来源下拉框）；表格独立滚动且表头 sticky 固定无穿透，底部保留统计栏。
  - **活动记录**：第 1 行合并标题 + 动态/待审批计数 + `保留最近 500 条`；待审批卡片限制 `max-height: 28vh` 可滚动避免挤压时间线；第 2 行为事件类型标签页与搜索框，`.activity-timeline` 独立滚动且条目紧凑化。
- **验证**：
  - `npm run build`、`npm test`（**2/2**）、`npm run test:e2e`（**6/6**）全部通过。
  - `1280×720` 滚动实测：`产物中心` `scrollerH = 532px`、`bodyScrollTop = 0`、`thead th` 固定在 `143.796875px`；`活动记录` `scrollerH = 531px`、`bodyScrollTop = 0`；目视检查 `artifacts-compact-720.png` 与 `activity-compact-720.png` 无像素穿透。

## 构建总览上下区块紧凑化 — 2026-12-26

- **布局优化（`src/features/Builds.tsx`、`src/workspace.css`）**：
  - 顶部由 5 行合并为 2 行：
    - 第 1 行合并标题 `构建总览`、内联统计（`全部` / `运行中` / `失败` / `成功率`）、同步周期提示与 `同步状态` / `触发构建` 按钮；移除冗余副标题与重复的 `最近构建` 行。
    - 第 2 行合并状态标签页、搜索框、账号/项目筛选与优先级排序按钮（窄屏自动换行）。
  - 底部合并压缩为单行：
    - 表底统计栏收紧内边距；`项目概况` 改为单行可点击项目芯片（再次点击取消筛选，含状态图标与分支 tooltip），`最近活动` 改为单行标题 + 摘要 + 时间。
  - 构建列表行垂直内边距收紧至 `10px`，矮屏回退阈值降至 `max-height: 620px`。
- **验证**：
  - `npm run build`、`npm test`（**2/2**）、`npm run test:e2e`（**6/6**）全部通过。
  - 20 条构建记录实测：`1440×940` 列表高度由 **`309px` → `705px`**（显示 11+ 行）；`1280×720` 列表高度由 **`89px` → `485px`**（显示 8 行，无外层滚动）；表头固定无像素穿透。目视确认 `builds-compact-1440.png` 与 `builds-compact-720.png`。

## 构建总览固定顶部与列表独立滚动 — 2026-12-26

- **布局改动（`src/App.tsx`、`src/features/Builds.tsx`、`src/workspace.css`）**：
  - 仅在 `page === 'builds'` 时为 `.page-body` 添加 `page-body-fixed`（`display: flex; flex-direction: column; overflow: hidden;`），不影响其他页面滚动行为。
  - 将 `Builds` 包裹在 `.builds-layout` 中，固定 `.page-heading`、`.build-summary`、`.build-panel > .section-heading`、`.build-tabs`、`.table-toolbar`、`.table-footer` 与 `.bottom-panels`，仅 `.build-panel > .table-scroll` 独立滚动。
  - 将 `.build-panel .runs-table` 改为 `border-collapse: separate; border-spacing: 0;`，`thead th` 使用 `position: sticky; top: 0; z-index: 2; background: var(--surface-soft);`，修复滚动时表头上方露出行边缘像素的问题。
  - 在 `max-height: 780px` 的较矮窗口下优雅回退为 `.page-body-fixed` 可滚动且 `.table-scroll` 保留 `max-height: 55vh`，避免列表被底部概况压缩至单行。
- **验证**：
  - `npm run build`、`npm test`（**2/2**）、`npm run test:e2e`（**6/6**）全部通过。
  - 20 条构建记录 Playwright 滚动实测（`1440×940` 与 `1280×720`）：滚动 `scroller.scrollTop = 400` 后 `bodyScrollTop` 保持 `0`、`thead th` 位置像素不变（`334.5625px`）；目视确认两张截图均无表头上方像素穿透，矮屏下保留 5+ 行列表高度。

## 搜索框光标与全局可点击指针修复 — 2026-12-26

- **全局样式（`src/workspace.css`）**：
  - 统一覆盖所有可交互元素的悬停指针：为 `button:not(:disabled)`、`[role=button]`、`[role=switch]`、`a[href]`、`select:not(:disabled)`、`input[type=checkbox|radio]` 与 `label.check-line` 显式设置 `cursor: pointer`，禁用态（含 `label.check-line:has(input:disabled)`）统一为 `cursor: not-allowed`。
  - 显式设置 `input, textarea { caret-color: var(--text); }`；为 `.global-search input` 和 `.filter-search input` 增加 `padding: 0 2px;`（避免 macOS WKWebView 在 `padding: 0` + `overflow: clip` 下裁剪起始位置的闪烁光标），同时收窄容器 `gap` 至 `5px` 保持视觉对齐；补充 `.filter-search:focus-within { border-color: var(--control); }` 焦点边框反馈。
- **桌面窗口聚焦（`src-tauri/src/desktop.rs`）**：
  - 在 `setup` 中 `WebviewWindowBuilder::from_config(...).build()?` 之后调用 `let _ = window.set_focus();`，降低 macOS 窗口刚创建/钥匙串授权返回后 WKWebView 未拿到 first responder 导致悬停指针和光标异常的概率。
- **验证**：
  - `npm run build`、`npm test`（**2/2**）、`npm run test:e2e`（**6/6**）与 `cargo check --all-targets` 全部通过；计算样式校验确认 32 个启用交互元素均为 `cursor: pointer`、2 个禁用按钮为 `cursor: not-allowed`，`.global-search input` / `.filter-search input` 均为 `border-radius: 0px`、`padding: 0px 2px`、显式 `caret-color`，`.filter-search:focus-within` 边框为 `var(--control)`。
  - 重新构建 [Uniaction.app](file:///Users/smile/workspace/uniaction/src-tauri/target/release/bundle/macos/Uniaction.app)（27.55 MiB，Rust release 耗时 49.64 秒），校验 `dist` 逐文件一致并完成 ad hoc 签名验证，已重启新包（PID 78101）。
- **未覆盖项**：真实 macOS 桌面窗口内的光标闪烁与 hover 指针手感需由用户在重启后的新包中实机确认。

## 监控仓库选择器：限定当前账号范围、更新倒序与筛选排序 — 2026-12-26

- **后端（`src-tauri/src/core/projects.rs`）**：
  - 默认排序改为按更新时间倒序：GitHub 使用 `user/repos?affiliation=...&sort=updated&direction=desc`（支持 `updated` / `pushed` / `name`），GitLab 使用 `projects?membership=true&order_by=last_activity_at&sort=desc`（常规 `page` + `x-next-page` 分页，并正确处理末页空 `x-next-page` 头）。
  - 移除 GitHub 全局 `search/repositories` 调用：搜索时仅扫描当前账号有权限的 `user/repos`（按范围复用缓存页面，带 `MAX_SCAN_PAGES = 20` 上限与 ETag `304` 校验），在本地执行关键词匹配、可见性过滤与排序，杜绝搜出全站无关公开仓库。
  - 缓存仓库记录新增可选字段 `updatedAt`、`pushedAt`、`visibility`、`archived`、`ownerLogin`、`isOwner`，保留既有 `enabled` 与 `groupTag`；缓存键升级至 `v2`（无需数据库结构迁移），支持本地 `scope=enabled`（已监控）零请求筛选。
  - GitLab `scope=member` 基于 `membership=true` 结果本地剔除 `isOwner=true` 仓库；`scope=owner` 与 `visibility` 透传至服务端参数。
- **前端（`src/core/models.ts`、`src/components/ProjectPicker.tsx`、`src/features.css`）**：
  - 新增范围分段按钮（`全部` / `我的` / `协作与组织` / `已监控`；Jenkins 仅展示 `全部` / `已监控`）、可见性下拉（`全部可见性` / `私有` / `公开`）与排序下拉（`最近更新` / `最近推送` [GitHub] / `名称 A–Z`）。
  - 搜索仍保持显式 Enter/点击提交，输入时不触发请求；私有仓库显示锁图标，副标题显示分支与相对更新时间。
- **测试与验证**：
  - `src-tauri/src/core/project_tests.rs` 覆盖 GitHub 默认倒序、仅扫 `user/repos` 搜索、缓存复用、本地 `enabled` 筛选、GitLab 过滤/排序/安全分页、304 与刷新保留监控状态、不可信 `Link` 拦截与限流冷却。
  - `tests/workspace.spec.ts` 扩展验证范围按钮、可见性/排序下拉、手动搜索、重置与缓存状态，并查看了 `test-results/project-picker.png` 截图。
  - `npm run core:check`、`npm run core:test`（**27/27**）、`npx tsc --noEmit && npm run build`、`npm test`（**2/2**）、`npm run test:e2e`（**6/6**）全部通过。
- 重新构建 macOS release 包 [Uniaction.app](file:///Users/smile/workspace/uniaction/src-tauri/target/release/bundle/macos/Uniaction.app)（27.55 MiB，Rust release 耗时 58.07 秒；包内含新版 `uniaction`、`uniaction-server` 与 `uniaction-runner`，`dist` 资源逐文件一致），完成 ad hoc 签名并通过 `codesign --verify --deep --strict --verbose=2`，已关闭旧进程并启动新包（PID 68720）。
- **未覆盖项**：自动化接口检查均基于本机 loopback HTTP fixture 验证，真实账号实测待用户在新包中确认。

## 通用构建矩阵 Phase 4（门禁通知、产物库与发布闭环） — 2026-12-25

- 在 `src-tauri/src/core/pipelines.rs` 的 `refresh_pipeline_run` 中仅于状态**变更**时派发工作区事件（`waiting_approval` → `approval/warning`，`succeeded` → `build/success`，`failed` → `build/error`），避免重复轮询产生重复通知；在 `src-tauri/src/core/notifications.rs` 中将 `approval/warning` 映射为 `pipeline.waiting_approval` 通知规则事件；在 `src/App.tsx` 左侧“构建矩阵”导航上显示待确认门禁数量徽标。
- 扩展 `src/core/models.ts` 中 `Artifact` 的可选流水线字段，并更新 `src/features/Artifacts.tsx` 与 `src/features/Pipelines.tsx`：
  - 严格保持“构建成功 ≠ 自动发布”；已同步的 `package` 产物在计划详情“来源与依赖”和“产物中心”均可直接打开既有 `DeployDialog`（保留二次确认与哈希校验）。
  - GitHub Actions 远端产物（带 `externalUrl`）渲染“打开”外链按钮；尚未上传到控制面的执行器本地产物（`storageState: "runner"`）显式标记“执行器本地”，避免触发无效的本机路径操作或下载请求。
- 新增通用接入文档 `docs/RECIPES.md`，说明 `runner.json`、`UNIACTION_BUILD_*` 环境变量、`adopted-dependencies.json` 回执、`uniaction-runner` 三种运行模式与 GitHub Actions 主动轮询约定。
- `node scripts/with-rust.mjs cargo check --manifest-path src-tauri/Cargo.toml --all-targets --locked`、`npm run core:test -- --locked`（**27/27**，新增 `waiting_approval` 通知事件去重断言）、`npm run build`、`npm test`（**2/2**）、`npm run test:e2e`（**6/6**，新增流水线产物打开 `DeployDialog` 与远端产物外链回归）及 `git diff --check` 全部通过。
- 重新构建 macOS release 包 `Uniaction.app`（27.45 MiB，Rust release 耗时 48.70 秒；包内含 `uniaction-server` 与 4.5 MB 的 `uniaction-runner`，9 个前端资源与 `dist` 逐文件一致）与独立 `src-tauri/target/release/uniaction-runner`（耗时 22.46 秒），完成 ad hoc 签名并通过 `codesign --verify --deep --strict --verbose=2`。已启动新包（PID 54596），因重签名触发 macOS 钥匙串授权弹窗（`SecurityAgent` 在前台），待用户授权后打开主窗口。
- 说明：本阶段全部自动化检查使用受控 fixture 与本机 mock HTTP 服务，尚未在真实多端工具链、局域网 Windows 构建机或真实远端 GitHub Actions / 发布目标上联调。

## 通用构建矩阵 Phase 3（局域网 Agent API 与 GitHub Actions 主动轮询） — 2026-12-25

- 新增 `src-tauri/src/core/agent_server.rs` 与独立监听句柄：默认关闭（`agentLanEnabled: false`，默认端口 `19422`），Web 与 MCP 仍锁死 `127.0.0.1`；手动开启后仅在独立端口挂载 `/api/v1/build-agent/*`，并强制校验 `ConnectInfo` 来源 IP（仅放行回环、RFC1918、link-local 与 Tailscale `100.64.0.0/10`）及执行器 Bearer Token 的 SHA-256 哈希（常时间比较，禁用执行器立即拒绝）。`server.rs` 禁止 Web 会话修改 `agentLanEnabled` 与 `agentLanPort`。
- 实现完整的单槽租约协议：`GET /identity`、`POST /heartbeat`、`POST /claim`、`POST /jobs/{id}/report`、`PUT/GET /artifacts/{id}/data`（流式上传至临时文件校验字节数与 SHA-256 后原子落盘并标记 `stored: true`）。`uniaction-runner` 补充了跨执行器依赖产物按需下载与校验逻辑。
- 在 `src-tauri/src/core/pipelines.rs` 中新增 `reconcile_pipelines` 并接入后台轮询：回收过期租约（置 `interrupted`）、按 `runnerLabel` 串行 dispatch GitHub Actions 工作流、按 `request_id` 关联运行记录、去重同步 jobs/steps 进度到 `pipeline_logs`、自动抓取非过期远端 Artifact 元数据与 `sha256` digest（标记 `storageState: "remote"`）、支持远端取消。
- 在 `src/features/Pipelines.tsx` 的“配方与执行器”页签新增局域网监听开关、端口配置与本机局域网地址复制条，执行器列表显示在线状态点，构建详情“来源与依赖”展示远端任务链接。
- `npm run core:test -- --locked` 全部 **27 项 Rust 测试通过**（新增 `agent_tests.rs` 2 项端到端测试，分别覆盖 Agent API 认证/单槽租约/脱敏日志/产物上传校验/下载/禁用拒绝/租约过期回收，以及基于 mock HTTP 的 GitHub Actions 串行调度/步骤同步/远端产物登记/取消）。
- `node scripts/with-rust.mjs cargo check --manifest-path src-tauri/Cargo.toml --all-targets --locked`、`npm run build`、`npm test`（2/2）、`npm run test:e2e`（5/5）及 `git diff --check` 全部通过；源码中无 `bota`、`floe`、`libmpv` 硬编码。
- 说明：本阶段联调使用本机 mock HTTP 服务与回环 TCP 监听，尚未在真实局域网 Windows 打包机或真实 GitHub Actions 上实跑验证。

## 通用构建矩阵 Phase 2（隔离 Checkout、Recipe 契约与 `uniaction-runner`） — 2026-12-25

- 新增共享执行模块 `src-tauri/src/core/runner.rs`，实现本机 Recipe 配置校验（URL、私网/Tailscale 白名单、独立非嵌套 `work_root`/`archive_root`、仓库白名单、参数数组、占位符转义与安全产物 Glob）、`git clone --no-checkout` → `--detach <source_sha>` → 可选 LFS/递归子模块隔离检出、环境变量脱敏与敏感令牌剔除、`UNIACTION_BUILD_*` 标准变量注入、依赖 SHA-256 与 `adopted-dependencies.json` 回执校验、`manifest.json` / `build.log` 归档及不可覆盖的 attempt 目录。
- 在 `src-tauri/src/core/secrets.rs` 提取可复用的 `redact_with` 函数，避免桌面核心与 Runner 重复维护脱敏正则。
- 新增独立 Rust 二进制 `src-tauri/src/bin/uniaction-runner.rs`（已在 `src-tauri/Cargo.toml` 声明），支持 `--check` 配置自检、`--local-job` 离线单任务隔离执行、以及面向 Phase 3 Agent API 的心跳/租约/日志分批上报/断线 `pending` 续报与 `uploads` 续传循环。
- 测试过程中修复了一个真实的短命子进程输出竞态：`run_argv` 改为在 `child.wait()` 后先等待 stdout/stderr 读任务完成再排空通道，确保最后一行日志不会丢失并被完整脱敏。
- `node scripts/with-rust.mjs cargo check --manifest-path src-tauri/Cargo.toml --all-targets --locked` 通过（含桌面端、`uniaction-server` 与 `uniaction-runner`）。
- `npm run core:test -- --locked` 全部 **25 项 Rust 测试通过**（新增 4 项 runner 测试，覆盖 URL/LAN IP/嵌套目录/Glob 安全、占位符转义、真实临时 Git 仓库隔离检出/脱敏/依赖回执校验/归档与进程树取消）。
- 使用真实编译出的 `src-tauri/target/debug/uniaction-runner` 完成 `--check` 与 `--local-job` 冒烟验证，成功产出 `package`/`log`/`provenance` 3 类归档产物；`git diff --check` 通过，源码中无 `bota`、`floe`、`libmpv` 等项目硬编码。
- 说明：局域网 Agent API 服务端、GitHub Actions 主动轮询与真实 `bota` 配方联调属于 Phase 3，本阶段尚未开启任何局域网端口。

## 通用构建矩阵 Phase 1（数据模型、计划编排与 UI） — 2026-12-25

- 新增增量迁移 `src-tauri/migrations/003_pipelines.sql`（`user_version` 2 → 3），建立 `build_profiles`、`build_runners`、`pipeline_runs`、`pipeline_jobs`、`pipeline_logs`、`pipeline_events` 六张独立表，不改变既有业务表与外键。
- 新增 `src-tauri/src/core/pipelines.rs`，实现零项目硬编码的通用配方管理、执行器注册（数据库仅存 `tokenHash`，`snapshot` 与 `pipeline_snapshot` 均剔除 `tokenHash`/`leaseHash`/`requestHash`）、固定 40 位提交 SHA 解析（GitHub/GitLab）、幂等 `requestId` 与参数冲突校验、`builds/*` 命名空间不可变 tag 创建、`chain` 两阶段依赖门禁（`waiting_approval` → `approve`）及单节点重试（已采用依赖的上游禁止重试）。`server.rs` 已将 `register_build_runner`、`remove_build_runner` 限制为仅桌面端可调用。
- 新增前端模型、服务契约与页面 `src/features/Pipelines.tsx`，在左侧导航新增“构建矩阵”入口（平台总览、构建记录、配方与执行器、新建构建计划与详情弹窗）。原有构建总览、产物中心、本地构建、发布目标、活动记录与设置页面未改变既有交互。
- `node scripts/with-rust.mjs cargo check --manifest-path src-tauri/Cargo.toml --all-targets --locked` 通过（含桌面目标）。
- `npm run core:test -- --locked` 全部 **21 项 Rust 测试通过**，包含新增的 v2→v3 迁移保数据测试、配方与 tag 命名空间校验、执行器令牌哈希与脱敏、以及基于本地 mock HTTP 的 `chain` 计划幂等/tag/门禁/重试/日志去重端到端测试（使用 `Secrets::memory()` 隔离系统钥匙串）。
- `npm run build`（`tsc --noEmit` + Vite 构建）、`npm test`（2 项单元测试）与 `npm run test:e2e`（**5 项浏览器回归**，含新增的构建矩阵配置配方/注册执行器/生成计划/查看来源详情测试）全部通过，并检查了 `test-results/pipeline-matrix.png` 截图。远端 Git API 与浏览器测试均使用受控 fixture，不代表真实 provider 联调或实际打包执行（隔离执行器与 `uniaction-runner` 属于 Phase 2）。
- 已审查变更范围并执行 `git diff --check`，源码中无 `bota`、`floe`、`libmpv` 等项目硬编码。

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
