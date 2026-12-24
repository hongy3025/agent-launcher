# AGENTS.md

本文件为在本仓库中协作的 AI Coding Agent 提供项目结构、构建测试命令与开发约束说明。

## 项目概览

- **项目名称**：`agent-launcher`
- **语言与工具链**：Rust（Edition 2024），目标平台为 Windows
- **核心目标**：作为原生 Windows `PATH` 包装器替代 `.cmd` / `.bat` 脚本，避免交互式 `Ctrl+C` 触发 `Terminate batch job (Y/N)?` 提示，并统一环境变量注入、前置参数拼接与 `PATH` 查找行为。
- **设计文档**：[docs/spec.md](docs/spec.md)

## 代码结构

| 路径 | 职责说明 |
| --- | --- |
| `src/main.rs` | 主流程入口：解析身份、加载配置、确定模式（Managed / Bypass）、拼接参数、查找目标程序并执行子进程 |
| `src/identity.rs` | 通过 `std::env::current_exe()` 提取 `self_dir`、`group_name`，判断是否以 `!` 结尾进入直通模式以及是否为默认名 `agent-launcher` |
| `src/config.rs` | 优先查找 HOME 目录（`HOME` / Windows 回退 `USERPROFILE`），再回退到同目录的 `agent-launcher.yaml` / `.yml`；使用 `serde_yaml::Value::apply_merge()` 支持 YAML `<<:` 合并键；大小写不敏感匹配 group；解析 `command`、`args`（含末尾 `%*`/`$*`/`$@` 剥离）与 `environments` |
| `src/path_lookup.rs` | 跳过 `self_dir`（含规范化与大小写比对），按 `PATH` 与 `PATHEXT` 查找真实可执行文件；提供 `strip_dir_from_path` |
| `src/runner.rs` | 构建子进程 `Command`（`.cmd`/`.bat` 经由 `cmd.exe /d /c`，其余直接启动）；调用 `SetConsoleCtrlHandler(None, TRUE)` 忽略自身 `Ctrl+C` 并透传子进程退出码 |
| `src/error.rs` | 定义 `LauncherError` 及其退出码映射（`Usage` -> `2`，`CommandNotFound` -> `127`，其余 -> `1`） |
| `tests/integration.rs` | 端到端集成测试，模拟临时目录、环境变量注入、参数顺序、退出码透传及 `!` 直通模式 |

## 常用开发命令

```powershell
# 类型检查
cargo check

# 运行全部单元测试与集成测试
cargo test

# 构建发布版本（启用 lto、strip、opt-level="z"、codegen-units=1、panic="abort"）
cargo build --release
```

## 开发与修改约束

1. **保持 `Ctrl+C` 与终端透明性**：子进程必须继承当前 `stdin` / `stdout` / `stderr`，且主进程在等待子进程前需通过 `SetConsoleCtrlHandler` 忽略控制台中断信号，避免中断卡死或吞掉子进程退出码。
2. **防止递归自调用**：`path_lookup` 必须可靠跳过 `self_dir`（注意 Windows 路径大小写、末尾分隔符及 `\\?\` 前缀规范化差异）。
3. **直通模式语义**：`<group>!.exe` 在有配置时仅读取该 group 的 `command`（以支持诸如 `omp.bat` 的扩展名解析），必须忽略 `args` 与 `environments`。
4. **配置兼容**：解析配置时需保留 `value.apply_merge()`，确保 YAML 锚点与 `<<:` 合并键继续工作；group 名称在 Windows 上保持 ASCII 大小写不敏感匹配。
5. **测试同步**：任何涉及身份识别、配置解析、路径查找或启动行为的改动，都应补充或更新单元测试及 `tests/integration.rs`，并在提交前运行 `cargo test` 验证全部通过。
6. **工作区注意**：`.gitignore` 中已忽略 `/install.cmd`、`Cargo.lock` 与 `/target/`，请勿意外提交本地构建或安装脚本产物。
