# `agent-launcher` 设计规格（Spec）

日期：2026-11-22  
项目路径：`D:\AI\agent-launcher`  
语言与构建目标：Rust（Windows x86_64/ARM64，Linux x86_64）

### Linux 平台约定

下文中的 `.exe`、`PATHEXT`、批处理和控制台事件规则仅适用于 Windows。Linux 使用以下约定：

- 入口为复制的程序或软链接 `<group>` / `<group>!`，组名保留点号并区分大小写。配置位于入口所在目录，软链接不改变配置位置。
- `command` 含 `/` 时按绝对路径或相对调用方工作目录解析，否则按 `PATH` 顺序精确匹配可执行的普通文件。跳过入口目录、其目录别名以及指回当前启动器的文件链接。
- 字符串 `args` 按 POSIX 引号和反斜杠规则切分，不执行 shell 展开。调用者参数保留原始字节。
- CLI 直接替换当前进程，保留进程 ID、标准流、信号与退出状态。GUI 入口以独立进程组后台启动目标，标准流连接到 `/dev/null`，启动成功即返回 0。

---

## 1. 背景与目标

在 Windows 下通过 `PATH` 包装常见 AI agent harness（`codex`、`omp`、`agy` 等）以注入代理环境变量和默认参数时，传统 `.cmd` 批处理存在两个痛点：
1. 交互式终端中按 `Ctrl+C` 会触发 `cmd.exe` 硬编码的 `Terminate batch job (Y/N)?` 提示，容易卡住人工或自动化编排（如 `herdr agent send-keys ... ctrl+c`）。
2. PowerShell、cmd、Git Bash 以及 `CreateProcess` 直接调用对 `.cmd` / `.ps1` 的解析优先级不一致。

**`agent-launcher.exe`** 是一个原生 Windows 可执行文件（单文件、无控制台批处理包装弹窗）。用户只需将编译产物 `agent-launcher.exe` 复制并重命名为目标命令名（如 `codex.exe`、`omp.exe`、`agy.exe`）放到 `PATH` 最前面的目录，并在同目录维护一份 `agent-launcher.yaml`（或 `.yml`），即可自动完成：
- 按自身可执行文件名匹配配置组；
- 注入该组配置的环境变量与默认参数；
- 自动跳过自身所在目录，按 `PATH` 顺序定位并启动真正的目标程序；
- 支持以 `!` 结尾的“直通模式”重命名（如 `omp!.exe`），跳过参数与环境变量注入，直接透传调用真实程序。

---

## 2. 目录与文件约定

- **可执行文件**：
  - 源码编译产物：`agent-launcher.exe`
  - 部署方式：复制并重命名为 `<group>.exe`（正常模式）或 `<group>!.exe`（直通模式），置于 `PATH` 靠前的目录（如 `D:\app\shims\`）。
- **配置文件查找顺序**（与当前运行的 `.exe` 同级目录）：
  1. `<exe_dir>\agent-launcher.yaml`
  2. `<exe_dir>\agent-launcher.yml`
  - 若两者都不存在：
    - 正常模式下报错退出（提示缺少配置文件，除非后续明确允许无配置退化，当前建议明确报错以免误以为代理已注入）。
    - 直通模式（`<group>!.exe`）下无需配置文件即可直接按 `<group>` 查找并透传启动真程序。

---

## 3. 配置文件格式（`agent-launcher.yaml` / `.yml`）

顶层为映射表，每个键为一个 `group` 名称（在 Windows 上按**大小写不敏感**匹配）：

```yaml
codex:
  command: codex
  args: --sandbox danger-full-access --ask-for-approval never --model gpt-6-luna %*
  environments:
    - HTTPS_PROXY=http://192.168.1.2:7890
    - HTTP_PROXY=http://192.168.1.2:7890

omp:
  command: omp.bat
  environments:
    HTTP_PROXY: http://192.168.1.2:7890
    HTTPS_PROXY: http://192.168.1.2:7890

agy:
  # 省略 command 时默认等同于 group 名（即 agy）
  args:
    - --some-flag
  environments:
    - HTTPS_PROXY=http://192.168.1.2:7890
```

### 字段说明

1. **`command`**（可选，`string`）
   - 指定真实要启动的程序名或路径。
   - **省略或为空时**：默认使用当前 `group` 名（例如 `agy.exe` 对应 `command = "agy"`）。
   - **可不包含扩展名**（如 `codex`），也可**显式指定扩展名**（如 `omp.bat`、`codex.exe`），或直接写**绝对/相对路径**。
2. **`args`**（可选，`string` 或 `string[]`）
   - 字符串形式：按类 shell 引号规则切分为参数列表；若末尾带有 `%*`（或 `$*` / `$@`），自动剥离该占位符，并将调用方传入的命令行参数追加在后面（默认前置参数 + 透传参数）。
   - 数组形式：按数组元素顺序作为前置参数，再追加调用方传入的参数。
3. **`environments`**（可选，`string[]` 或 `map<string, string>`）
   - 列表形式：每项为 `KEY=VALUE`（按第一个 `=` 分割，允许值中包含 `=`）。
   - 映射表形式：键值对 `{ KEY: "VALUE" }`。
   - 仅注入到子进程环境中，不影响外层 shell。

---

## 4. 运行模式与解析流程

### 4.1 识别调用身份

1. 通过 `std::env::current_exe()` 获取当前路径 `exe_path`，提取：
   - `self_dir`：可执行文件所在目录（同时计算 `canonicalize` 路径用于可靠去重比较）。
   - `stem`：不含 `.exe` 的文件名主干（例如 `codex.exe` → `codex`，`omp!.exe` → `omp!`）。
2. 判断模式：
   - **直通模式（Bypass）**：`stem` 以 `!` 结尾（如 `omp!`），剥离末尾 `!` 得到 `group_name = "omp"`。
   - **正常模式（Managed）**：`group_name = stem`。

> 特殊情况：若直接运行未重命名的 `agent-launcher.exe`（且配置中无 `agent-launcher` group），打印简明用法说明并退出（退出码 `2`）。

### 4.2 加载配置与选择参数

- **正常模式**：
  - 读取同目录 `agent-launcher.yaml` / `.yml`（不存在则报错退出）。
  - 查找与 `group_name` 匹配的 group（Windows 下大小写不敏感）；未找到则报错退出（提示可在配置文件中补充该 group）。
  - 读取 `command`（默认 `group_name`）、`args` 与 `environments`。
- **直通模式（`<group>!.exe`）**：
  - 若同目录存在配置文件且包含 `group_name`，**仅读取其 `command`**（例如 `omp!.exe` 仍可解析到 `omp.bat`），**忽略 `args` 与 `environments`**；
  - 若无配置文件或无该 group，则直接以 `command = group_name` 启动；
  - 原样透传调用方传入的全部命令行参数，不注入任何配置环境变量。

### 4.3 按 `PATH` 顺序查找真程序（跳过自身目录）

1. 若 `command` 包含路径分隔符（`\` 或 `/`）：
   - 直接将该路径作为目标（相对路径基于当前工作目录或 `self_dir`？按标准惯例基于当前工作目录，若无扩展名则按可执行扩展名探测）。
2. 若 `command` 为纯文件名：
   - 读取 `PATH` 环境变量，按顺序遍历每个目录 `dir`：
     - 若 `dir`（及其 `canonicalize` 结果）与 `self_dir` 相同，**跳过该目录**（彻底避免递归调用自身或同目录的其他 `!` launcher）。
     - 若 `command` **已包含扩展名**（如 `omp.bat`、`omp.exe`）：检查 `dir.join(command)` 是否为普通文件。
     - 若 `command` **不包含扩展名**：依次探测可执行扩展名。扩展名列表取 `PATHEXT`（默认 `.COM;.EXE;.BAT;.CMD`，过滤掉不可由 `CreateProcess`/`cmd` 直接执行的 `.PS1`/`.MSC` 等），或优先 `.exe`、`.com`、`.cmd`、`.bat`，命中第一个存在的文件即返回。
   - 若遍历完 `PATH` 仍未找到，输出清晰错误信息（列出查找的 `command` 与已跳过的 `self_dir`），返回退出码 `127`（或 `1`）。

> **关于子进程的 `PATH`**：子进程继承原 `PATH`（不删除 `self_dir`），这样如果一个 agent（如 `omp`）内部再通过 `PATH` 调用另一个被包装的 agent（如 `agy`），依然能命中包装后的 `agy.exe`；而真程序本身与我们的 `self_dir` 不同名或位于后续路径，不会产生冲突（除非真程序内部硬写同名递归调用，这种情况极为罕见，后续如有需要可通过 `AGENT_LAUNCHER_STRIP_SELF_PATH=1` 控制）。

---

## 5. 启动与信号处理（Windows）

1. **进程启动方式**：
   - 若解析出的真程序扩展名为 `.cmd` 或 `.bat`：通过 `cmd.exe /d /c <resolved_path> <args...>` 启动。
   - 否则（`.exe` / `.com` 等原生可执行文件）：直接 `Command::new(<resolved_path>).args(<args...>)` 启动，不经过 `cmd.exe`。
   - 继承当前进程的 `stdin` / `stdout` / `stderr`（保障 TUI、ConPTY、颜色、光标与交互完全透明）。
2. **`Ctrl+C` 与退出码透传**：
   - 在启动子进程前（或等待前），调用 Windows API `SetConsoleCtrlHandler(None, TRUE)`，让 `agent-launcher.exe` 自身忽略控制台 `CTRL_C_EVENT` 信号；
   - 同控制台进程组中的子进程依然会正常收到 `Ctrl+C` 并执行自身的优雅中断/退出逻辑；
   - `agent-launcher.exe` 阻塞等待 `child.wait()` 结束，并将子进程的退出码原样返回（无任何 `Terminate batch job (Y/N)?` 提示）。
3. **排错辅助**：
   - 支持环境变量 `AGENT_LAUNCHER_DEBUG=1`：在 `stderr` 打印解析到的模式、group、真程序路径、最终参数与注入的环境变量键名（不默认开启，避免干扰正常输出与 JSON 管道）。

---

## 6. 技术栈与 Crate 选型

- `serde` + `serde_yaml`（或 `serde_yml`）：解析 `agent-launcher.yaml` / `.yml`。
- `winsplit`（或轻量引号切分函数）：解析字符串形式的 `args`（正确处理双引号、空格与转义）。
- `windows-sys`（启用 `Win32_System_Console`）：调用 `SetConsoleCtrlHandler`。
- `thiserror`：结构化内部错误与清晰的用户诊断输出。

---

## 7. 测试计划

1. **单元测试**：
   - 文件名识别：`codex.exe` → 正常模式 `codex`；`omp!.exe` → 直通模式 `omp`；大小写不敏感匹配。
   - 配置解析：`agent-launcher.yaml` 与 `.yml` 优先级；`command` 省略回退；`args` 字符串（含末尾 `%*` 剥离）与列表两种写法；`environments` 列表与映射表两种写法。
   - `PATH` 查找：跳过 `self_dir`（含路径规范化/大小写/末尾反斜杠差异）、有/无扩展名按 `PATHEXT` 顺序命中真程序、找不到时报错。
   - 直通模式：`omp!.exe` 在保留 `command: omp.bat` 的同时忽略 `args` 与 `environments`。
2. **集成测试**：
   - 构造临时目录模拟 `self_dir` 与下游 `real_dir`，验证环境变量注入、参数拼接顺序（默认前置参数 + 透传参数）、退出码透传，以及 `!` 直通模式确实不注入配置参数与环境变量。
