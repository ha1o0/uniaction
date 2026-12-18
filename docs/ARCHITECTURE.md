# Uniaction 架构与开发契约

## 完整目录结构

```text
uniaction/
  AGENTS.md
  README.md
  package.json
  vite.config.ts
  tsconfig.json
  index.html
  public/
  docs/
    ARCHITECTURE.md
    PROGRESS.md
    VALIDATION.md
  scripts/
    dev-web.mjs
  src/
    main.tsx
    App.tsx
    styles.css
    components/
      ui.tsx
      Shell.tsx
      RunDetail.tsx
    core/
      models.ts
      contracts.ts
      services/workspace.ts
      providers/registry.ts
      runtime/index.ts
      runtime/tauri.ts
      runtime/http.ts
      format.ts
    features/
      Builds.tsx
      Artifacts.tsx
      Local.tsx
      Targets.tsx
      Activity.tsx
      Settings.tsx
    test/
  src-tauri/
    Cargo.toml
    build.rs
    tauri.conf.json
    capabilities/default.json
    migrations/001_initial.sql
    icons/
    src/
      main.rs
      lib.rs
      desktop.rs
      bin/uniaction-server.rs
      core/
        mod.rs
        models.rs
        db.rs
        secrets.rs
        providers.rs
        local.rs
        artifacts.rs
        deploy.rs
        notifications.rs
        server.rs
  tests/
    workspace.spec.ts
```

## 依赖方向

React → WorkspaceService → PlatformProvider / RuntimeAdapter → Tauri IPC 或 HTTP → Rust Core → SQLite / 系统凭据库 / 上游 API / 本机进程。

`src/core/contracts.ts` 是运行时和平台适配器的 TypeScript 定义。`src/core/models.ts` 是序列化模型。`src-tauri/migrations/001_initial.sql` 是数据库初始化 Schema；Rust 启动时通过 schema version 在事务内迁移。

前端适配器负责统一调用契约；Rust 平台注册表实现 GitHub、GitLab 和 Jenkins 的实际 HTTP 协议。UI 不拼接上游 URL，也不持有 Token。所有实例保存独立 account id，所有构建保存原始 external id，避免跨账号碰撞。

## 生命周期与安全边界

- 账号凭据保存到系统凭据库，数据库只保存引用。新增或编辑先验证凭据，成功后再持久化；失效账号不会使其它账号刷新失败。
- 运行日志分批写入 SQLite，以游标分页；界面虚拟滚动。原始输出在写入前脱敏，取消时终止整个进程树。
- 产物下载和本地归集均保存到管理目录；归集创建独立副本，保留源文件，避免再次构建覆盖历史版本。下载先写临时文件，校验并原子重命名，成功后再更新状态。
- 主分支、正式环境、覆盖发布与外部写操作都通过核心层校验。MCP 默认禁写，开启后仍须在桌面批准每个请求；调用者不能通过参数自行批准。
- SSH 使用本机 OpenSSH 与 SSH Agent，启用严格主机密钥校验，不将私钥或密码写入配置。需要先由用户在系统中建立主机信任。
- Web 和 MCP 仅监听 loopback，使用随机 bearer token，拒绝不可信 Origin；token 存放系统凭据库，开发脚本仅通过进程环境传递临时 token。
- 通知和部署失败独立记入事件，不能将失败伪装为构建成功。退出前取消活跃子进程；重启时将中断的记录标记为取消。

## 分阶段交付

严格按 PRD Phase 1 → 2 → 3 → 4 开发。验证区分三类：本机实际运行、可控 HTTP / 进程 fixture、需要用户真实账号或目标机器的联调。所有限制与检查结果写入 `VALIDATION.md`。
