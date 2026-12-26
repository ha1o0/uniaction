# 实施进度

2026-12-23 桌面平台适配补充。已统一 macOS、Linux 和 Windows 的前置命令，支持自定义 Cargo 目录，加入 macOS Dock 恢复窗口、托盘失败回退、Linux 打包依赖、平台使用说明和三系统 CI。本机 Apple Silicon 的原生代码检查、release 应用打包和实际启动通过，12 项核心测试、2 项单元测试、3 项浏览器回归及独立服务检查通过。Linux / Windows 本轮尚未在各自系统重新编译，新增 CI 尚未运行。详细结果见 VALIDATION.md。

- [x] 安装并验证 Rust 原生工具链（MSVC Build Tools、Windows SDK、桌面 release 编译与启动通过）
- [x] 定义目录、运行时、平台接口及 SQLite Schema
- [x] Phase 1：桌面壳、多账号 GitHub、构建日志与产物下载（受控测试通过，真实账号待配置）
- [x] Phase 2：本地构建、产物归集、Release、通知（核心与 UI 构建通过）
- [x] Phase 3：发布目标、SSH、自定义脚本、历史对比、新平台（本机与受控接口验证通过，SSH 真机待配置）
- [x] Phase 4：受控 MCP、Web 运行时、回归验证（Windows 本机与受控接口通过，NSIS 安装包已生成）
- [x] 通用构建矩阵 Phase 1：SQLite 003 迁移、配方与执行器注册、固定 SHA 计划/幂等/`builds/*` tag/`chain` 门禁/单节点重试核心与 UI（21 项 Rust、2 项单元、5 项浏览器回归通过）
- [x] 通用构建矩阵 Phase 2：隔离 Checkout + Recipe 契约 + Rust `uniaction-runner` 二进制（25 项 Rust 测试及二进制 `--check` / `--local-job` 冒烟通过）
- [x] 通用构建矩阵 Phase 3：局域网 Agent API（默认关闭、私网白名单）与 GitHub Actions 主动轮询（27 项 Rust、2 项单元、5 项浏览器回归通过）
- [x] 通用构建矩阵 Phase 4：串联门禁通知、产物库与发布目标闭环 + `docs/RECIPES.md`（27 项 Rust、2 项单元、6 项浏览器回归通过；真实多端工具链/局域网 Windows/远端发布目标待联调）

2026-12-23 收尾确认：正式桌面 EXE 已启动并响应，Kettu 浏览器已打开连接 Rust 核心的 Web 页面；12 项 Rust、2 项单元、3 项浏览器检查及独立服务检查均通过。真实账号、SSH、系统通知展示、安装器实际安装和其他操作系统仍需对应环境联调。

阶段之间先完成相应类型检查、构建、核心行为验证和变更审查。未配置真实凭据的外部服务只报告受控测试结果。
