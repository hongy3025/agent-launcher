# agent-launcher

原生 Windows / Linux `PATH` 包装器，用于统一管理并启动各类 AI agent CLI（如 `codex`、`omp`、`agy` 等）。

## Linux 快速开始

在 Linux 上用 Rust 编译，将入口放在真实命令之前的独立目录。可以复制或创建软链接，无需 `.exe` 后缀。以下示例假定已安装 `codex`：

```bash
cargo build --release
shims="$HOME/.local/share/agent-launcher/shims"
mkdir -p "$shims"
ln -s "$PWD/target/release/agent-launcher" "$shims/codex"
ln -s "$PWD/target/release/agent-launcher" "$shims/codex!"
export PATH="$shims:$PATH"
```

在 `$shims/agent-launcher.yaml` 中配置：

```yaml
codex:
  args: --model 'my model'
  environments:
    HTTPS_PROXY: http://127.0.0.1:7890
```

运行 `codex` 时注入参数和环境变量；运行 `codex!` 时只使用配置的 `command`，未配置则直接查找 `codex`。

- 组名区分大小写、保留文件名中的点。使用软链接时，配置放在链接旁，而非链接目标旁。
- 按原名查找有执行权限的文件，跳过入口目录和指回当前启动器的链接。也可指定绝对路径或相对当前工作目录的路径。脚本需要执行权限和正确的 shebang。
- 字符串 `args` 按 POSIX 引号和转义规则拆分，不执行变量替换或命令替换。列表参数逐项传入。
- CLI 由目标进程直接接管，保留终端、信号和退出状态。`agent-launcher-gui` 在独立进程组后台启动目标，关闭标准流连接，不显示 Windows 弹窗。
- 如需不依赖 glibc 的 x86_64 静态版，安装 musl 工具链后运行 `rustup target add x86_64-unknown-linux-musl` 和 `cargo build --release --target x86_64-unknown-linux-musl`，产物位于 `target/x86_64-unknown-linux-musl/release/`。

## Windows 使用场景

在 Windows 下通过 `PATH` 包装命令行工具以注入代理环境变量或默认参数时，传统的 `.cmd` / `.bat` 脚本存在两个常见问题：

1. **交互式中断卡死**：在终端按 `Ctrl+C` 时，`cmd.exe` 会弹出硬编码的 `Terminate batch job (Y/N)?` 提示，容易打断人工操作或自动化编排工具。
2. **解析行为不一致**：PowerShell、cmd、Git Bash 以及 `CreateProcess` 直接调用对 `.cmd` / `.ps1` 的解析优先级与行为各不相同。

`agent-launcher.exe` 是一个原生单文件 Windows 可执行程序。将其复制并重命名为目标命令名（例如 `codex.exe`）放在 `PATH` 靠前的目录中，即可透明完成环境变量注入、前置参数拼接与真实程序定位启动。

## 核心特性

- **按可执行文件名自动匹配配置**：`codex.exe` 自动匹配配置中的 `codex` 组（Windows 下大小写不敏感）。
- **直通模式（Bypass）**：将可执行文件命名为 `<group>!.exe`（如 `omp!.exe`），自动跳过配置中的 `args` 与 `environments`，仅按 `command`（若有）查找真实程序并原样透传参数。
- **自动跳过自身目录防递归**：按 `PATH` 顺序查找目标程序时，自动跳过当前 `.exe` 所在目录（含路径规范化与大小写比对），避免递归调用自身。
- **支持 YAML 锚点与合并键（`<<:`）**：可在 `agent-launcher.yaml` / `.yml` 中复用公共代理环境变量或参数配置。
- **无痛 `Ctrl+C` 与退出码透传**：通过 Windows API `SetConsoleCtrlHandler` 让包装器自身忽略 `CTRL_C_EVENT`，由子进程正常处理中断信号，并将子进程退出码原样返回。
- **原生与脚本兼容**：`.cmd` / `.bat` 目标通过 `cmd.exe /d /c` 启动；`.exe` / `.com` 等原生程序直接启动，不经过 `cmd.exe`，完整保留 TUI / ConPTY 交互体验。

## Windows 构建与部署

### 1. 编译

需要 Rust 工具链（Edition 2024）：

```powershell
cargo build --release
```

编译产物位于 `target\release\agent-launcher.exe`。

### 2. 部署

1. 准备一个位于系统 `PATH` 靠前位置的目录（例如 `D:\app\shims\`）。
2. 将 `agent-launcher.exe` 复制到该目录，并重命名为目标命令名：
   - 正常模式：`<group>.exe`（如 `codex.exe`、`omp.exe`、`agy.exe`）
   - 直通模式：`<group>!.exe`（如 `omp!.exe`）
3. 在同一目录下创建 `agent-launcher.yaml`（或 `agent-launcher.yml`）。

> 若直接运行未重命名的 `agent-launcher.exe`（且配置中未定义 `agent-launcher` 组），程序会输出简明用法并退出（退出码 `2`）。

## 配置文件说明

程序会按以下顺序查找第一个存在的配置文件（`~` 在 Linux 上取 `HOME`，在 Windows 上依次取非空的 `HOME` / `USERPROFILE`）：

1. `~/agent-launcher.yaml`
2. `~/agent-launcher.yml`
3. 入口文件同目录 `agent-launcher.yaml`
4. 入口文件同目录 `agent-launcher.yml`

### 配置示例

```yaml
x-proxy-env: &proxy_env
  HTTP_PROXY: http://127.0.0.1:7890
  HTTPS_PROXY: http://127.0.0.1:7890

codex:
  command: codex
  args: --sandbox danger-full-access --ask-for-approval never %*
  environments:
    <<: *proxy_env

omp:
  command: omp.bat
  environments:
    - HTTPS_PROXY=http://127.0.0.1:7890
    - HTTP_PROXY=http://127.0.0.1:7890

agy:
  # 省略 command 时默认使用 group 名（即 agy）
  args:
    - --some-flag
  environments:
    <<: *proxy_env
```

### 字段说明

- **`command`**（可选，字符串）：真实目标程序名或路径。省略或为空时默认使用当前 `group` 名。支持纯文件名（如 `codex`、`omp.bat`）或相对/绝对路径。
- **`args`**（可选，字符串或字符串列表）：
  - **字符串形式**：按类 shell 引号规则切分；若末尾为 `%*`、`$*` 或 `$@`，会自动剥离该占位符，并在末尾追加调用方传入的参数。
  - **列表形式**：按顺序作为前置参数，再追加调用方传入的参数。
- **`environments`**（可选，字符串列表或键值映射）：
  - **列表形式**：每项为 `KEY=VALUE`（按第一个 `=` 分割）。
  - **映射形式**：键值对 `{ KEY: VALUE }`（支持字符串、数字、布尔值标量，以及 YAML `<<:` 合并键）。
  - 仅注入子进程环境，不影响外层终端会话。

## 环境变量开关与退出码

### 调试与高级选项

- `AGENT_LAUNCHER_DEBUG=1`：向 `stderr` 输出解析到的模式、group、gui 标记、配置文件路径、目标程序路径、最终参数以及注入的环境变量键名（不会打印变量值）。
- `AGENT_LAUNCHER_STRIP_SELF_PATH=1`：从传递给子进程的 `PATH` 中移除当前 launcher 所在目录（默认保留，以便被包装的 agent 内部仍可通过 `PATH` 调用其他被包装的工具）。

### 退出码

- `2`：直接运行 `agent-launcher.exe` 触发用法提示。
- `127`：在 `PATH`（或指定路径）中未找到目标程序。
- `1`：配置文件缺失/解析失败、未匹配到 group、环境变量格式错误或子进程启动/等待失败。
- **其他**：原样透传子进程的退出码。

## 测试

```powershell
cargo test
```

更多设计细节请参见 [docs/spec.md](docs/spec.md)。
