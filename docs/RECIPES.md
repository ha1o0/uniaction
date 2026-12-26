# 通用执行器与配方接入指南

Uniaction 本体不包含任何特定项目的构建脚本。任何跨平台应用、原生依赖或 CI/CD 流程都可以通过本机配置接入 `uniaction-runner`。

## 1. 安全与架构原则

- 构建配方只保存在各台执行器本机配置文件中，控制台仅选择配方标识（`recipeKey`），不会把网页输入拼接成 shell 命令。
- 所有步骤以参数数组直接启动子进程，敏感令牌（`UNIACTION_RUNNER_TOKEN` 等）在启动前从子进程环境剔除，日志输出写入前自动脱敏。
- 每次尝试都会在 `<work_root>/<run>/<job>/<attempt>` 中执行隔离的 `git clone --no-checkout` + `--detach <source_sha>`（按需拉取 LFS 与递归子模块），产物、日志与 `manifest.json` 保存在独立的 `<archive_root>` 目录且不覆盖历史版本。
- 构建成功只完成归档，不会自动发布；发布必须在产物中心或计划详情中显式点击“发布”并完成确认。

## 2. 配置示例（`runner.json`）

```json
{
  "url": "http://192.168.1.100:19422",
  "allow_lan_http": true,
  "work_root": "~/uniaction-runner/work",
  "archive_root": "~/uniaction-runner/archive",
  "upload_artifacts": true,
  "git_transport": "ssh",
  "allowed_repositories": ["owner/my-app", "owner/native-dep"],
  "recipes": {
    "app-macos": {
      "accepts_dependencies": true,
      "steps": [
        ["python3", "{config_dir}/recipes/build_app.py", "--platform", "macos"]
      ],
      "artifacts": [".build-output/*"]
    },
    "dep-macos": {
      "accepts_dependencies": false,
      "steps": [
        ["bash", "{config_dir}/recipes/build_dep.sh", "{version}"]
      ],
      "artifacts": ["dist/*.tar.gz"]
    }
  }
}
```

- `url`：仅允许 `https://`，或回环 `http://127.0.0.1`，或开启 `allow_lan_http: true` 时的私网 / link-local / Tailscale（`100.64.0.0/10`）地址。
- `work_root` 与 `archive_root` 必须相互独立且不能嵌套。
- 步骤占位符：`{workspace}`、`{archive}`、`{config_dir}`、`{version}`、`{build_number}`、`{platform}`。字面花括号写成 `{{` / `}}`。
- 产物 Glob 必须位于工作目录内，禁止绝对路径和 `..`。

## 3. 配方脚本契约

执行器为每个步骤注入以下环境变量：

| 变量 | 说明 |
| --- | --- |
| `UNIACTION_BUILD_VERSION` | 语义版本号（如 `1.2.3`） |
| `UNIACTION_BUILD_NUMBER` | 正整数构建号 |
| `UNIACTION_BUILD_PLATFORM` | 目标平台标识（如 `macos` / `windows` / `linux` / `ios` / `android` / `tvos` / `android-tv`） |
| `UNIACTION_BUILD_SOURCE_SHA` | 不可变的 40 位提交 SHA |
| `UNIACTION_BUILD_TAG` | 可选 `builds/*` tag |
| `UNIACTION_BUILD_ARCHIVE` | 本次 attempt 的归档目录 |
| `UNIACTION_BUILD_DEPENDENCIES` | 冻结依赖清单 JSON 文件路径（含 `resolved_path` 与 `sha256`） |
| `UNIACTION_BUILD_DEPENDENCY_RECEIPT` | 依赖采用回执文件路径 |

如果任务包含上游依赖，配方必须设置 `"accepts_dependencies": true`，并在采用完成后向 `UNIACTION_BUILD_DEPENDENCY_RECEIPT` 写入与输入完全匹配的 JSON 数组：

```json
[{"id": "<artifact-id>", "sha256": "<64-char-hex>"}]
```

## 4. 启动执行器

```sh
# 1. 自检配置（不连接控制面、不执行构建）
uniaction-runner --config /path/to/runner.json --check

# 2. 离线单任务隔离调试
uniaction-runner --config /path/to/runner.json --local-job /path/to/job.json

# 3. 连接 Uniaction 工作台（在“构建矩阵 → 配方与执行器”开启局域网监听并注册令牌）
UNIACTION_RUNNER_TOKEN=<once-shown-token> \
  uniaction-runner --config /path/to/runner.json
```

Windows PowerShell 中使用 `$env:UNIACTION_RUNNER_TOKEN = "<once-shown-token>"`。

## 5. GitHub Actions 主动轮询（可选）

对于 Linux、Android 等云端构建端，在配方中选择“GitHub Actions”执行方式：
- 控制面按 `runnerLabel` 串行触发 `workflow_dispatch`，并传入 `job_id`、`attempt`、`request_id`、`repository`、`source_sha`、`version`、`build_number`、`recipe`。
- 工作流 `run-name` 中包含 `${{ inputs.request_id }}`，控制面无需公网回调即可定时轮询步骤进度和远端 Artifact 链接。
- 若需从私有仓库检出源码，在对应 GitHub 仓库的 Secrets 中配置读取令牌即可。
